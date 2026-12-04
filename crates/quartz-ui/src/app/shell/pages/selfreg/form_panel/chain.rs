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

impl FormPanel {
    pub(in crate::app::shell) fn render_chain_panel(
        &self,
        view: &FormPanelView<'_>,
        ui: &Widgets<'_>,
        placement: PanelPlacement,
        cx: &Context<SelfRegScreen>,
    ) -> Stateful<Div> {
        let shell_formatter = view.context.env.read(cx).formatter;

        let Some(Form::Chain(form)) = &self.form else {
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
                    .child(shell_formatter.text(Msg::FocusBasics)),
            )
            .child(self.chain_field(view, ui, Field::Name, Msg::SelfregFormName, None, cx))
            .child(self.chain_field(
                view,
                ui,
                Field::Marker,
                Msg::SelfregFormMarker,
                Some(shell_formatter.text(Msg::FocusRitualHelp)),
                cx,
            ))
            .child(self.chain_divider(ui))
            .child(
                div()
                    .ramp(ui, Ramp::BodyStrong)
                    .text_color(ui.palette.text_secondary)
                    .child(shell_formatter.text(Msg::FocusTask)),
            )
            .child(shell_formatter.text(Msg::FocusTaskType))
            .child(ui.segmented(
                "chain-task",
                [
                    Segment {
                        id: "chain-fixed",
                        label: shell_formatter.text(Msg::SelfregFixedTask),
                        value: TaskMode::Fixed,
                    },
                    Segment {
                        id: "chain-open",
                        label: shell_formatter.text(Msg::FocusTaskOpen),
                        value: TaskMode::Open,
                    },
                ],
                form.task,
                |mode| {
                    cx.listener(move |this, _, _, cx| {
                        if let Some(Form::Chain(form)) = &mut this.selfreg_view.forms.form {
                            form.task = mode;
                            this.selfreg_view.forms.dirty = true;
                        }
                        cx.notify();
                    })
                },
            ));
        if form.task == TaskMode::Fixed {
            fields = fields.child(self.chain_field(
                view,
                ui,
                Field::Duration,
                Msg::SelfregFormDuration,
                Some(shell_formatter.text(Msg::FocusDurationHelp)),
                cx,
            ));
        }
        fields = fields
            .child(shell_formatter.text(Msg::FocusWhere))
            .child(ui.segmented(
                "chain-where",
                [
                    Segment {
                        id: "chain-pc",
                        label: shell_formatter.text(Msg::SelfregOnComputer),
                        value: wire::selfreg::FocusObservability::OnComputer,
                    },
                    Segment {
                        id: "chain-away",
                        label: shell_formatter.text(Msg::SelfregOffComputer),
                        value: wire::selfreg::FocusObservability::OffComputer,
                    },
                ],
                form.observability,
                |mode| {
                    cx.listener(move |this, _, _, cx| {
                        if let Some(Form::Chain(form)) = &mut this.selfreg_view.forms.form {
                            form.observability = mode;
                            this.selfreg_view.forms.dirty = true;
                        }
                        cx.notify();
                    })
                },
            ))
            .child(self.chain_field(
                view,
                ui,
                Field::UnitType,
                Msg::SelfregFormUnit,
                Some(shell_formatter.text(Msg::TodayAnnotationsEditorNotePlaceholder)),
                cx,
            ))
            .child(self.chain_field(
                view,
                ui,
                Field::Arities,
                Msg::SelfregFormArities,
                Some(shell_formatter.text(Msg::FocusHierarchyHelp)),
                cx,
            ))
            .child(self.chain_divider(ui))
            .child(
                div()
                    .ramp(ui, Ramp::BodyStrong)
                    .text_color(ui.palette.text_secondary)
                    .child(shell_formatter.text(Msg::FocusReservation)),
            )
            .child(ui.segmented(
                "chain-reservation",
                [
                    Segment {
                        id: "chain-res-none",
                        label: shell_formatter.text(Msg::SelfregFormReservationNone),
                        value: ReservationMode::None,
                    },
                    Segment {
                        id: "chain-res-one",
                        label: shell_formatter.text(Msg::SelfregSingleStage),
                        value: ReservationMode::Single,
                    },
                    Segment {
                        id: "chain-res-two",
                        label: shell_formatter.text(Msg::SelfregTwoStages),
                        value: ReservationMode::Two,
                    },
                ],
                form.reservation,
                |mode| {
                    cx.listener(move |this, _, _, cx| {
                        if let Some(Form::Chain(form)) = &mut this.selfreg_view.forms.form {
                            form.reservation = mode;
                            this.selfreg_view.forms.dirty = true;
                        }
                        cx.notify();
                    })
                },
            ));
        if form.reservation != ReservationMode::None {
            fields = fields.child(self.chain_field(
                view,
                ui,
                Field::StageOne,
                Msg::SelfregStageOne,
                Some(shell_formatter.text(Msg::FocusDeadlineHelp)),
                cx,
            ));
            if form.reservation == ReservationMode::Two {
                fields = fields.child(self.chain_field(
                    view,
                    ui,
                    Field::StageTwo,
                    Msg::SelfregStageTwo,
                    None,
                    cx,
                ));
            }
            fields = fields.child(self.chain_field(
                view,
                ui,
                Field::PerCount,
                Msg::SelfregPerCount,
                Some(shell_formatter.text(Msg::FocusParameterizedHelp)),
                cx,
            ));
        }
        fields = fields.child(
            div()
                .ramp(ui, Ramp::Caption)
                .text_color(ui.palette.text_secondary)
                .child(shell_formatter.text(Msg::FocusSaveTogether)),
        );
        content = content.child(fields);
        let header = ui.panel_head(
            HeaderOptions {
                title: &shell_formatter.text(Msg::SelfregNewChain),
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
                shell_formatter.text(Msg::SelfregClose),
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
                    ButtonContent::Label(shell_formatter.text(Msg::SelfregCancel)),
                )
                .on_click(cx.listener(|this, _, _, cx| this.cancel_chain_form(cx))),
            )
            .child(
                ui.accent_button(
                    "save-chain-form",
                    Density::Standard,
                    ButtonContent::Label(shell_formatter.text(Msg::SelfregSaveChain)),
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
        view: &FormPanelView<'_>,
        ui: &Widgets<'_>,
        field: Field,
        _label: Msg,
        help: Option<String>,
        cx: &gpui_kit::App,
    ) -> Div {
        let shell_formatter = view.context.env.read(cx).formatter;

        use crate::app::widgets::{ControlState, FieldOptions, InputOptions};
        use gpui_kit::component::input::{Input, Textarea};
        let Some(Form::Chain(form)) = &self.form else {
            return div();
        };
        let label = shell_formatter.text(match field {
            Field::Name => Msg::SelfregFormName,
            Field::Marker => Msg::FocusMarker,
            Field::Duration => Msg::FocusLength,
            Field::UnitType => Msg::FocusUnit,
            Field::Arities => Msg::FocusArities,
            Field::StageOne => Msg::FocusStageOne,
            Field::StageTwo => Msg::FocusStageTwo,
            _ => Msg::FocusPerCount,
        });
        let error = if view.model.validation().is_some() {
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
        .map(|msg| shell_formatter.text(msg));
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
            state: if view.model.busy() {
                ControlState::Disabled
            } else {
                ControlState::Rest
            },
            ..Default::default()
        };
        let content = if let Some(input) = self.inputs.get(&field) {
            if field == Field::Marker {
                let Some(input) = self.marker.as_ref() else {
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
                        .disabled(view.model.busy()),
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
                        .disabled(view.model.busy()),
                );
                let input = if matches!(
                    field,
                    Field::Duration | Field::StageOne | Field::StageTwo | Field::PerCount
                ) {
                    input.child(
                        div()
                            .ramp(ui, Ramp::Caption)
                            .text_color(ui.palette.text_tertiary)
                            .child(shell_formatter.text(Msg::FocusMinutes)),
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
}
