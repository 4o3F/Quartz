use super::*;
use crate::{
    app::{
        metrics::{Density, Ramp},
        widgets::{ButtonContent, HeaderOptions, RampExt as _, Segment, Widgets},
    },
    layout::PanelPlacement,
};
use gpui_kit::{
    Div, InteractiveElement as _, IntoElement as _, ParentElement as _, Stateful, Styled as _, div,
};
impl SelfRegScreen {
    pub(in crate::app::shell) fn render_chain_panel(
        &self,
        ui: &Widgets<'_>,
        placement: PanelPlacement,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let shell = self.context.read(cx).clone();

        let Some(Form::Chain(form)) = &self.selfreg_view.form else {
            return div().id("chain-form-closed");
        };
        let mut content = ui.panel_content("chain-form-scroll");
        let mut fields = div()
            .flex()
            .flex_col()
            .gap(ui.metrics.space.l)
            .child(
                div()
                    .ramp(ui, Ramp::BodyStrong)
                    .text_color(ui.palette.text_secondary)
                    .child(shell.formatter.text(Msg::FocusBasics)),
            )
            .child(self.chain_field(ui, Field::Name, Msg::SelfregFormName, None, cx))
            .child(self.chain_field(
                ui,
                Field::Marker,
                Msg::SelfregFormMarker,
                Some(shell.formatter.text(Msg::FocusRitualHelp)),
                cx,
            ))
            .child(self.chain_divider(ui))
            .child(
                div()
                    .ramp(ui, Ramp::BodyStrong)
                    .text_color(ui.palette.text_secondary)
                    .child(shell.formatter.text(Msg::FocusTask)),
            )
            .child(shell.formatter.text(Msg::FocusTaskType))
            .child(ui.segmented(
                "chain-task",
                [
                    Segment {
                        id: "chain-fixed",
                        label: shell.formatter.text(Msg::SelfregFixedTask),
                        value: TaskMode::Fixed,
                    },
                    Segment {
                        id: "chain-open",
                        label: shell.formatter.text(Msg::FocusTaskOpen),
                        value: TaskMode::Open,
                    },
                ],
                form.task,
                |mode| {
                    cx.listener(move |this, _, _, cx| {
                        if let Some(Form::Chain(form)) = &mut this.selfreg_view.form {
                            form.task = mode;
                            this.selfreg_view.dirty = true;
                        }
                        cx.notify();
                    })
                },
            ));
        if form.task == TaskMode::Fixed {
            fields = fields.child(self.chain_field(
                ui,
                Field::Duration,
                Msg::SelfregFormDuration,
                Some(shell.formatter.text(Msg::FocusDurationHelp)),
                cx,
            ));
        }
        fields = fields
            .child(shell.formatter.text(Msg::FocusWhere))
            .child(ui.segmented(
                "chain-where",
                [
                    Segment {
                        id: "chain-pc",
                        label: shell.formatter.text(Msg::SelfregOnComputer),
                        value: wire::selfreg::FocusObservability::OnComputer,
                    },
                    Segment {
                        id: "chain-away",
                        label: shell.formatter.text(Msg::SelfregOffComputer),
                        value: wire::selfreg::FocusObservability::OffComputer,
                    },
                ],
                form.observability,
                |mode| {
                    cx.listener(move |this, _, _, cx| {
                        if let Some(Form::Chain(form)) = &mut this.selfreg_view.form {
                            form.observability = mode;
                            this.selfreg_view.dirty = true;
                        }
                        cx.notify();
                    })
                },
            ))
            .child(
                self.chain_field(
                    ui,
                    Field::UnitType,
                    Msg::SelfregFormUnit,
                    Some(
                        shell
                            .formatter
                            .text(Msg::TodayAnnotationsEditorNotePlaceholder),
                    ),
                    cx,
                ),
            )
            .child(self.chain_field(
                ui,
                Field::Arities,
                Msg::SelfregFormArities,
                Some(shell.formatter.text(Msg::FocusHierarchyHelp)),
                cx,
            ))
            .child(self.chain_divider(ui))
            .child(
                div()
                    .ramp(ui, Ramp::BodyStrong)
                    .text_color(ui.palette.text_secondary)
                    .child(shell.formatter.text(Msg::FocusReservation)),
            )
            .child(ui.segmented(
                "chain-reservation",
                [
                    Segment {
                        id: "chain-res-none",
                        label: shell.formatter.text(Msg::SelfregFormReservationNone),
                        value: ReservationMode::None,
                    },
                    Segment {
                        id: "chain-res-one",
                        label: shell.formatter.text(Msg::SelfregSingleStage),
                        value: ReservationMode::Single,
                    },
                    Segment {
                        id: "chain-res-two",
                        label: shell.formatter.text(Msg::SelfregTwoStages),
                        value: ReservationMode::Two,
                    },
                ],
                form.reservation,
                |mode| {
                    cx.listener(move |this, _, _, cx| {
                        if let Some(Form::Chain(form)) = &mut this.selfreg_view.form {
                            form.reservation = mode;
                            this.selfreg_view.dirty = true;
                        }
                        cx.notify();
                    })
                },
            ));
        if form.reservation != ReservationMode::None {
            fields = fields.child(self.chain_field(
                ui,
                Field::StageOne,
                Msg::SelfregStageOne,
                Some(shell.formatter.text(Msg::FocusDeadlineHelp)),
                cx,
            ));
            if form.reservation == ReservationMode::Two {
                fields = fields.child(self.chain_field(
                    ui,
                    Field::StageTwo,
                    Msg::SelfregStageTwo,
                    None,
                    cx,
                ));
            }
            fields = fields.child(self.chain_field(
                ui,
                Field::PerCount,
                Msg::SelfregPerCount,
                Some(shell.formatter.text(Msg::FocusParameterizedHelp)),
                cx,
            ));
        }
        fields = fields.child(
            div()
                .ramp(ui, Ramp::Caption)
                .text_color(ui.palette.text_secondary)
                .child(shell.formatter.text(Msg::FocusSaveTogether)),
        );
        content = content.child(fields);
        let header = ui.panel_head(
            HeaderOptions {
                title: &shell.formatter.text(Msg::SelfregNewChain),
                description: None,
                meta: None,
            },
            None,
            None,
            None,
            ui.icon_button(
                "close-chain-panel",
                Density::Standard,
                gpui_kit::assets::IconName::Close,
                shell.formatter.text(Msg::SelfregClose),
                crate::app::widgets::ControlState::Rest,
            )
            .on_click(cx.listener(|this, _, _, cx| this.cancel_chain_form(cx))),
        );
        let footer = div()
            .flex()
            .justify_end()
            .gap(ui.metrics.space.s)
            .child(
                ui.button(
                    "cancel-chain-form",
                    Density::Standard,
                    ButtonContent::Label(shell.formatter.text(Msg::SelfregCancel)),
                )
                .on_click(cx.listener(|this, _, _, cx| this.cancel_chain_form(cx))),
            )
            .child(
                ui.accent_button(
                    "save-chain-form",
                    Density::Standard,
                    ButtonContent::Label(shell.formatter.text(Msg::SelfregSaveChain)),
                )
                .on_click(cx.listener(|this, _, _, cx| this.save_complete_chain(cx))),
            );
        ui.panel(
            "chain-form-panel",
            placement,
            header,
            content,
            Some(footer.into_any_element()),
        )
    }
    fn chain_divider(&self, ui: &Widgets<'_>) -> Div {
        div()
            .w_full()
            .h(ui.metrics.layout.divider)
            .bg(ui.palette.stroke_divider)
    }
    fn chain_field(
        &self,
        ui: &Widgets<'_>,
        field: Field,
        _label: Msg,
        help: Option<String>,
        cx: &gpui_kit::App,
    ) -> Div {
        let shell = self.context.read(cx).clone();

        use crate::app::widgets::{ControlState, FieldOptions, InputOptions};
        use gpui_kit::component::input::{Input, Textarea};
        let Some(Form::Chain(form)) = &self.selfreg_view.form else {
            return div();
        };
        let label = shell.formatter.text(match field {
            Field::Name => Msg::SelfregFormName,
            Field::Marker => Msg::FocusMarker,
            Field::Duration => Msg::FocusLength,
            Field::UnitType => Msg::FocusUnit,
            Field::Arities => Msg::FocusArities,
            Field::StageOne => Msg::FocusStageOne,
            Field::StageTwo => Msg::FocusStageTwo,
            _ => Msg::FocusPerCount,
        });
        let error = if self.selfreg.validation().is_some() {
            match field {
                Field::Name if form.name.trim().is_empty() => Some(Msg::SelfregFormNameError),
                Field::Marker if form.marker.trim().is_empty() => Some(Msg::SelfregFormMarkerError),
                Field::Duration if chains::minutes(&form.duration).is_none() => {
                    Some(Msg::SelfregFormDurationError)
                }
                Field::Arities
                    if !form.arities.trim().is_empty()
                        && form
                            .arities
                            .split(',')
                            .any(|n| n.trim().parse::<std::num::NonZeroU32>().is_err()) =>
                {
                    Some(Msg::SelfregFormAritiesError)
                }
                _ => None,
            }
        } else {
            None
        }
        .map(|msg| shell.formatter.text(msg));
        let options = InputOptions {
            invalid: error.is_some(),
            mono: matches!(
                field,
                Field::Duration
                    | Field::Arities
                    | Field::StageOne
                    | Field::StageTwo
                    | Field::PerCount
            ),
            state: if self.selfreg.busy() {
                ControlState::Disabled
            } else {
                ControlState::Rest
            },
            ..Default::default()
        };
        let content = if let Some(input) = self.selfreg_view.inputs.get(&field) {
            if field == Field::Marker {
                let Some(input) = self.selfreg_view.marker.as_ref() else {
                    return div();
                };
                ui.text_area(
                    "chain-marker",
                    options,
                    Some(2),
                    Textarea::new(input)
                        .appearance(false)
                        .bordered(false)
                        .p_0()
                        .h(ui.line_height(Ramp::Body) * 2.)
                        .ramp(ui, Ramp::Body)
                        .disabled(self.selfreg.busy()),
                    Some(&format!("{} / 200", form.marker.chars().count())),
                )
                .into_any_element()
            } else {
                let input = ui.input(
                    format!("chain-field-{field:?}"),
                    options,
                    Input::new(input)
                        .appearance(false)
                        .bordered(false)
                        .p_0()
                        .ramp(ui, Ramp::Body)
                        .disabled(self.selfreg.busy()),
                );
                let input = if matches!(
                    field,
                    Field::Duration | Field::StageOne | Field::StageTwo | Field::PerCount
                ) {
                    input.child(
                        div()
                            .ramp(ui, Ramp::Caption)
                            .text_color(ui.palette.text_tertiary)
                            .child(shell.formatter.text(Msg::FocusMinutes)),
                    )
                } else {
                    input
                };
                if matches!(
                    field,
                    Field::Duration
                        | Field::Arities
                        | Field::StageOne
                        | Field::StageTwo
                        | Field::PerCount
                ) {
                    div().w(gpui_kit::px(120.)).child(input).into_any_element()
                } else {
                    input.into_any_element()
                }
            }
        } else {
            div().into_any_element()
        };
        ui.field(
            FieldOptions {
                label: Some(&label),
                required: matches!(field, Field::Name | Field::Marker),
                help: help.as_deref(),
                error: error.as_deref(),
            },
            content,
        )
    }
    pub(in crate::app::shell) fn cancel_chain_form(&mut self, cx: &mut Context<Self>) {
        let shell = self.context.read(cx).clone();

        self.cancel_chain_state();
        if self.selfreg_view.form.is_none()
            && shell.panel == Some(crate::app::shell::side_panel::SidePanel::SelfregForm)
        {
            self.set_panel(None, cx);
        }
        cx.notify();
    }
    fn save_complete_chain(&mut self, cx: &mut Context<Self>) {
        if let Some(Form::Chain(form)) = &self.selfreg_view.form
            && let Err(error) = form.validate_complete()
        {
            self.selfreg.set_validation(Some(error));
            cx.notify();
            return;
        }
        self.save_chain_form(cx);
    }
}
impl SelfRegScreen {
    pub(in crate::app::shell) fn render_focus_dialog(
        &self,
        ui: &Widgets<'_>,
        cx: &Context<Self>,
    ) -> Option<Div> {
        let shell = self.context.read(cx).clone();

        if let Some(confirmation) = &self.selfreg.abandon() {
            let title = shell.formatter.text(Msg::SelfregAbandon);
            let name = self
                .selfreg
                .chains()
                .iter()
                .find(|state| object_id(state) == &confirmation.object)
                .and_then(|state| {
                    if let wire::selfreg::FocusDefinitionView::Chain { definition } =
                        &state.definition
                    {
                        Some(definition.name.clone())
                    } else {
                        None
                    }
                });
            let body = div()
                .flex()
                .flex_col()
                .gap(ui.metrics.space.s)
                .text_color(ui.palette.text_secondary)
                .children(name)
                .child(
                    quartz_i18n::MessageKey::new("tray.selfreg.abandon_confirm")
                        .in_language(shell.formatter.language())
                        .into_owned(),
                );
            let actions = [
                ui.button(
                    "cancel-abandon-chain",
                    Density::Standard,
                    ButtonContent::Label(shell.formatter.text(Msg::SelfregCancel)),
                )
                .on_click(cx.listener(|this, _, _, cx| {
                    this.selfreg.set_abandon(None);
                    cx.notify();
                })),
                ui.button_in_state(
                    "confirm-abandon-chain",
                    Density::Standard,
                    ButtonContent::Label(shell.formatter.text(Msg::SelfregConfirm)),
                    crate::app::widgets::ButtonStyle::Accent,
                    if self.abandon_ready(cx) {
                        crate::app::widgets::ControlState::Rest
                    } else {
                        crate::app::widgets::ControlState::Disabled
                    },
                )
                .on_click(cx.listener(move |this, _, _, cx| {
                    if this.selfreg_visible(cx)
                        && let Some(uuid) = request_uuid()
                    {
                        let effect = this.selfreg.apply_confirm_abandon(uuid);
                        this.run_focus_effect(effect, cx);
                    }
                })),
            ];
            return Some(ui.dialog_smoke(ui.dialog(&title, body, actions)));
        }
        if self.selfreg_view.leave.is_some() {
            let title = shell.formatter.text(Msg::FocusDiscardTitle);
            let name = match self.selfreg_view.form.as_ref() {
                Some(Form::Chain(form)) => form.name.clone(),
                Some(Form::Policy(form)) => form.name.clone(),
                None => shell.formatter.text(Msg::SampleFocusDeepWork),
            };
            let body =
                div()
                    .text_color(ui.palette.text_secondary)
                    .child(shell.formatter.text_with(
                        Msg::FocusDiscardBody,
                        &[crate::format::Arg::Name.with(&name)],
                    ));
            let actions = [
                ui.button(
                    "discard-focus-changes",
                    Density::Standard,
                    ButtonContent::Label(shell.formatter.text(Msg::SelfregDiscard)),
                )
                .on_click(cx.listener(|this, _, _, cx| {
                    if let Some(page) = this.selfreg_view.leave.take() {
                        this.selfreg_view.form = None;
                        if this.context.read(cx).panel
                            == Some(crate::app::shell::side_panel::SidePanel::SelfregForm)
                        {
                            this.set_panel(None, cx);
                        }
                        this.selfreg_view.inputs.clear();
                        this.selfreg_view.dirty = false;
                        cx.emit(
                            crate::app::shell::pages::selfreg::host::SelfRegEvent::Navigate(page),
                        );
                        cx.notify();
                    }
                })),
                ui.accent_button(
                    "keep-focus-editing",
                    Density::Standard,
                    ButtonContent::Label(shell.formatter.text(Msg::SelfregKeepEditing)),
                )
                .on_click(cx.listener(|this, _, _, cx| {
                    this.selfreg_view.leave = None;
                    cx.notify();
                })),
            ];
            return Some(ui.dialog_smoke(ui.dialog(&title, body, actions)));
        }
        if let Some(copy) = &self.adjudication.copy {
            let body = div()
                .flex()
                .flex_col()
                .gap(ui.metrics.space.m)
                .child(shell.formatter.text(Msg::FocusCopyHelp))
                .child(
                    ui.text_area(
                        "ruling-copy-text",
                        crate::app::widgets::InputOptions {
                            active: true,
                            mono: true,
                            ..Default::default()
                        },
                        Some(1),
                        gpui_kit::component::input::Textarea::new(copy)
                            .appearance(false)
                            .bordered(false)
                            .p_0()
                            .ramp(ui, Ramp::Caption)
                            .font(ui.mono_font())
                            .w_full(),
                        None,
                    ),
                );
            let actions = [
                ui.button(
                    "cancel-ruling-copy",
                    Density::Standard,
                    ButtonContent::Label(shell.formatter.text(Msg::SelfregCancel)),
                )
                .on_click(cx.listener(|this, _, _, cx| {
                    this.adjudication.copy = None;
                    this.adjudication.state.copy_text = None;
                    cx.notify();
                })),
                ui.accent_button(
                    "confirm-ruling-copy",
                    Density::Standard,
                    ButtonContent::IconLabel(
                        gpui_kit::assets::IconName::Copy,
                        shell.formatter.text(Msg::AdjudicateCopy),
                    ),
                )
                .on_click(cx.listener(|this, _, _, cx| {
                    if let Some(text) = &this.adjudication.state.copy_text {
                        cx.write_to_clipboard(gpui_kit::ClipboardItem::new_string(text.clone()));
                    }
                    this.adjudication.copy = None;
                    this.adjudication.state.copy_text = None;
                    cx.notify();
                })),
            ];
            return Some(
                ui.dialog_smoke(
                    ui.dialog(&shell.formatter.text(Msg::FocusSummaryTitle), body, actions)
                        .max_w(gpui_kit::px(560.)),
                ),
            );
        }
        None
    }
}
