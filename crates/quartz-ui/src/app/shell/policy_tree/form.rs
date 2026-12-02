use super::super::selfreg::{Evaluation, Field};
use super::*;
use crate::{
    app::{
        metrics::{Density, Ramp},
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

impl AppShell {
    pub(in crate::app::shell) fn render_policy_form_panel(
        &self,
        ui: &Widgets<'_>,
        placement: PanelPlacement,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let Some(Form::Policy(form)) = &self.selfreg_screen.selfreg_view.form else {
            return div().id("policy-form-closed");
        };
        let mut content = ui
            .panel_content("policy-form-scroll")
            .gap(ui.metrics.space.l)
            .child(self.policy_form_field(ui, Field::Name, Msg::SelfregFormName, true))
            .child(self.policy_form_field(
                ui,
                Field::Description,
                Msg::SelfregFormDescription,
                false,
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
            ));
        }
        if form.evaluation != Evaluation::Manual {
            content = content.child(self.render_policy_rule_select(ui, form, cx));
        }
        if let Some(validation) = self.selfreg_screen.selfreg_view.validation {
            content = content.child(
                div()
                    .ramp(ui, Ramp::Caption)
                    .text_color(ui.palette.status_critical)
                    .child(self.formatter.text(validation)),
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
                    ButtonContent::Label(self.formatter.text(Msg::SelfregCancel)),
                )
                .on_click(cx.listener(|this, _, _, cx| {
                    if !this.selfreg_screen.selfreg_view.busy {
                        this.cancel_chain_form(cx);
                    }
                })),
            )
            .child(
                ui.accent_button(
                    "policy-form-save",
                    Density::Standard,
                    ButtonContent::Label(self.formatter.text(if form.existing {
                        Msg::SelfregSavePolicy
                    } else {
                        Msg::PolicySaveToLibrary
                    })),
                )
                .on_click(cx.listener(|this, _, _, cx| this.save_policy_form(cx))),
            )
            .into_any_element();
        let title = self.formatter.text(if form.existing {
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
        .track_focus(&self.panel_focus)
    }
    fn render_policy_strength_field(
        &self,
        ui: &Widgets<'_>,
        form: &PolicyForm,
        cx: &Context<Self>,
    ) -> AnyElement {
        let toggle = ui
            .toggle(
                "policy-strengthenable",
                ToggleOptions {
                    on: form.strengthenable,
                    label: Some(&self.formatter.text(if form.strengthenable {
                        Msg::SettingsOn
                    } else {
                        Msg::SettingsOff
                    })),
                    busy: self.selfreg_screen.selfreg_view.busy,
                    state: ControlState::Rest,
                },
            )
            .on_click(cx.listener(|this, _, _, cx| {
                if !this.selfreg_screen.selfreg_view.busy
                    && let Some(Form::Policy(form)) = &mut this.selfreg_screen.selfreg_view.form
                {
                    form.strengthenable = !form.strengthenable;
                    this.selfreg_screen.selfreg_view.dirty = true;
                    cx.notify();
                }
            }));
        ui.field(
            FieldOptions {
                label: Some(&self.formatter.text(Msg::PolicyStrengthenField)),
                ..Default::default()
            },
            div()
                .flex()
                .items_center()
                .justify_start()
                .gap(ui.metrics.space.m)
                .child(self.formatter.text(Msg::PolicyStrengthenEnabled))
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
    ) -> AnyElement {
        let invalid = field == Field::Name
            && matches!(&self.selfreg_screen.selfreg_view.form,Some(Form::Policy(form)) if form.name.trim().is_empty())
            && self.selfreg_screen.selfreg_view.validation.is_some();
        let options = InputOptions {
            invalid,
            state: if self.selfreg_screen.selfreg_view.busy {
                ControlState::Disabled
            } else {
                ControlState::Rest
            },
            ..Default::default()
        };
        let content = if field == Field::Description {
            if let Some(input) = &self.selfreg_screen.selfreg_view.marker {
                let count = match &self.selfreg_screen.selfreg_view.form {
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
                        .disabled(self.selfreg_screen.selfreg_view.busy),
                    Some(&format!("{count} / 500")),
                )
                .into_any_element()
            } else {
                div().into_any_element()
            }
        } else if let Some(input) = self.selfreg_screen.selfreg_view.inputs.get(&field) {
            ui.input(
                format!("policy-field-{field:?}"),
                options,
                Input::new(input)
                    .appearance(false)
                    .bordered(false)
                    .p_0()
                    .ramp(ui, Ramp::Body)
                    .disabled(self.selfreg_screen.selfreg_view.busy),
            )
            .into_any_element()
        } else {
            div().into_any_element()
        };
        let error = invalid.then(|| self.formatter.text(Msg::SelfregFormNameError));
        ui.field(
            FieldOptions {
                label: Some(&self.formatter.text(label)),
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
        cx: &Context<Self>,
    ) -> AnyElement {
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
                label: self.formatter.text(label),
            }),
            form.kind,
            |kind| {
                cx.listener(move |this, _, _, cx| {
                    if this.selfreg_screen.selfreg_view.busy {
                        return;
                    }
                    if let Some(Form::Policy(form)) = &mut this.selfreg_screen.selfreg_view.form {
                        form.kind = kind;
                        this.selfreg_screen.selfreg_view.dirty = true;
                    }
                    cx.notify();
                })
            },
        );
        ui.field(
            FieldOptions {
                label: Some(&self.formatter.text(Msg::RulesMetaKind)),
                help: Some(&self.formatter.text(Msg::PolicyKindHelp)),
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
        cx: &Context<Self>,
    ) -> AnyElement {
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
                        label: Some(&self.formatter.text(label)),
                        description: Some(&self.formatter.text(help)),
                        state: if self.selfreg_screen.selfreg_view.busy {
                            ControlState::Disabled
                        } else {
                            ControlState::Rest
                        },
                    },
                )
                .on_click(cx.listener(move |this, _, _, cx| {
                    if this.selfreg_screen.selfreg_view.busy {
                        return;
                    }
                    if let Some(Form::Policy(form)) = &mut this.selfreg_screen.selfreg_view.form {
                        form.evaluation = mode;
                        this.selfreg_screen.selfreg_view.dirty = true;
                    }
                    cx.notify();
                })),
            );
        }
        ui.field(
            FieldOptions {
                label: Some(&self.formatter.text(Msg::PolicyCheckMode)),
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
        cx: &Context<Self>,
    ) -> AnyElement {
        let selected = self
            .selfreg_screen
            .selfreg_view
            .rule_choices
            .iter()
            .find(|(_, name, version)| {
                *name == form.rule_name && version.to_string() == form.rule_version
            })
            .map(|(label, _, _)| label.clone())
            .unwrap_or_else(|| {
                self.formatter
                    .text(if self.selfreg_screen.selfreg_view.rule_choices_loading {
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
                if self.selfreg_screen.selfreg_view.busy {
                    ControlState::Disabled
                } else {
                    ControlState::Rest
                },
            )
            .w_full()
            .on_click(cx.listener(|this, _, _, cx| {
                if this.selfreg_screen.selfreg_view.busy {
                    return;
                }
                this.selfreg_screen.selfreg_view.rule_choices_open =
                    !this.selfreg_screen.selfreg_view.rule_choices_open;
                cx.notify();
            }));
        let mut choice = div()
            .flex()
            .flex_col()
            .gap(ui.metrics.space.xs)
            .child(trigger);
        if self.selfreg_screen.selfreg_view.rule_choices_open {
            let mut menu = div()
                .flex()
                .flex_col()
                .p(ui.metrics.space.xs)
                .bg(ui.palette.bg_flyout)
                .border_1()
                .border_color(ui.palette.stroke_surface)
                .rounded(ui.metrics.radius.control);
            if self.selfreg_screen.selfreg_view.rule_choices.is_empty() {
                menu = menu.child(self.formatter.text(Msg::PolicyChooseRule));
            }
            for (index, (label, name, version)) in self
                .selfreg_screen
                .selfreg_view
                .rule_choices
                .iter()
                .enumerate()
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
                        if this.selfreg_screen.selfreg_view.busy {
                            return;
                        }
                        if let Some(Form::Policy(form)) = &mut this.selfreg_screen.selfreg_view.form
                        {
                            form.rule_name = name.clone();
                            form.rule_version = version.to_string();
                            this.selfreg_screen.selfreg_view.dirty = true;
                        }
                        this.selfreg_screen.selfreg_view.rule_choices_open = false;
                        cx.notify();
                    })),
                );
            }
            choice = choice.child(menu.into_any_element());
        }
        let field = ui.field(
            FieldOptions {
                label: Some(&self.formatter.text(Msg::PolicyCheckRule)),
                help: Some(&self.formatter.text(Msg::PolicyRuleHelp)),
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
                    .child(self.formatter.text(Msg::PolicyRecordedAs)),
            )
            .child(
                div()
                    .font(ui.mono_font())
                    .child(format!("{} · v{}", form.rule_name, form.rule_version)),
            )
            .child(
                div()
                    .text_color(ui.palette.text_secondary)
                    .child(self.formatter.text(Msg::PolicyRuleUpgrade)),
            );
        let new = ui
            .button_in_state(
                "policy-create-rule",
                Density::Compact,
                ButtonContent::Label(self.formatter.text(Msg::PolicyNewRule)),
                ButtonStyle::Link,
                ControlState::Rest,
            )
            .on_click(cx.listener(|this, _, _, cx| {
                // Keep the policy draft while creating its check rule.
                let dirty = this.selfreg_screen.selfreg_view.dirty;
                this.selfreg_screen.selfreg_view.dirty = false;
                this.set_page(super::super::Page::Rules, cx);
                this.selfreg_screen.selfreg_view.dirty = dirty;
                if this.page == super::super::Page::Rules {
                    this.open_new_rule_set(cx);
                    this.set_rule_editor_kind(wire::rules::RuleKind::PolicyCheck, cx);
                }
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
    pub(in crate::app::shell) fn load_policy_rule_choices(&mut self, cx: &mut Context<Self>) {
        let Some(link) = self.live.as_ref().map(|l| l.link.clone()) else {
            return;
        };
        let Some(Form::Policy(form)) = &self.selfreg_screen.selfreg_view.form else {
            return;
        };
        let object = form.id.clone();
        let instance = self.selfreg_screen.selfreg_view.instance.clone();
        let formatter = self.formatter;
        self.selfreg_screen.selfreg_view.rule_choices.clear();
        self.selfreg_screen.selfreg_view.rule_choices_loading = true;
        cx.spawn(async move |this, cx| {
            let result = async {
                let tree = link.request(wire::rules::RuleSetsTreeRequest { kind: wire::rules::RuleKind::PolicyCheck }).await?;
                let mut choices = Vec::new();
                for node in tree.nodes.into_iter().filter(|node| node.enabled) {
                    let response = link.get_rule_set(node.key, wire::rules::RuleView::Own).await?;
                    let detail = crate::model::RuleSetDetail::from_protocol(response);
                    for entry in detail.entries.iter().filter(|entry| entry.entry_kind == wire::rules::RuleEntryKind::Rule && entry.state == wire::rules::RuleEntryState::Effective) {
                        if let Some(id) = &entry.rule_id {
                            choices.push((
                                format!("{} · {} v{}", formatter.rule_entry_label(&entry.label), detail.name, detail.version),
                                format!("{}/{id}", detail.key),
                                detail.version,
                            ));
                        }
                    }
                }
                Ok::<_, crate::link::LoadDataError>(choices)
            }.await;
            let _ = this.update(cx, |this, cx| {
                if this.selfreg_screen.selfreg_view.instance != instance || !matches!(&this.selfreg_screen.selfreg_view.form, Some(Form::Policy(form)) if form.id == object) {
                    return;
                }
                this.selfreg_screen.selfreg_view.rule_choices_loading = false;
                match result {
                    Ok(choices) => this.selfreg_screen.selfreg_view.rule_choices = choices,
                    Err(error) => this.selfreg_screen.selfreg_view.error = Some(error),
                }
                cx.notify();
            });
        }).detach();
    }
}
