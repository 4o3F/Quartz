//! The approved error card and connecting state, shared by startup and main windows.

use super::{
    Ramp, RampExt as _, Widgets,
    icons::{AppAssets, BrandMarkSize, IconVariant},
    metrics::Density,
    widgets::{ButtonContent, ChipTone, RingSize, RingTone},
};
use crate::{
    failure::{
        DetailGroup, DetailLine, DetailsExpansion, Failure, FailureAction, FailurePresentation,
        Severity,
    },
    format::{Formatter, Msg},
    text_scale::TextScale,
};
use gpui_kit::{
    AnyElement, ClipboardItem, Context, Div, EventEmitter, InteractiveElement as _, IntoElement,
    ParentElement as _, Render, Styled as _, Window,
    assets::IconName,
    component::{ActiveTheme as _, Icon, scroll::ScrollableElement as _},
    div, px,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ActionEmphasis {
    Primary,
    Secondary,
}

/// A running recovery action disables both recovery buttons until the result arrives.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum RecoveryActivity {
    #[default]
    Idle,
    StartingCore,
}

#[derive(Debug)]
pub(crate) struct FailureScreen {
    failure: Option<Failure>,
    formatter: Formatter,
    expansion: DetailsExpansion,
    activity: RecoveryActivity,
    text_scale: TextScale,
}
impl EventEmitter<FailureAction> for FailureScreen {}
impl FailureScreen {
    fn action_button(
        &self,
        ui: &Widgets<'_>,
        action: FailureAction,
        emphasis: ActionEmphasis,
    ) -> crate::app::widgets::Button {
        let label = action.label(self.formatter);
        let content = if action == FailureAction::CopyDetails {
            ButtonContent::IconLabel(IconName::Copy, label)
        } else {
            ButtonContent::Label(label)
        };
        if self.activity == RecoveryActivity::StartingCore && action != FailureAction::Exit {
            ui.disabled_button(action.element_id(), Density::Standard, content)
        } else {
            match emphasis {
                ActionEmphasis::Primary => {
                    ui.accent_button(action.element_id(), Density::Standard, content)
                }
                ActionEmphasis::Secondary => {
                    ui.button(action.element_id(), Density::Standard, content)
                }
            }
        }
    }

    pub(crate) fn new(
        failure: Option<Failure>,
        formatter: Formatter,
        text_scale: TextScale,
    ) -> Self {
        let expansion = failure
            .as_ref()
            .map_or(DetailsExpansion::Collapsed, |failure| {
                failure.kind().details_expansion()
            });
        Self {
            failure,
            formatter,
            expansion,
            activity: RecoveryActivity::Idle,
            text_scale,
        }
    }
    #[cfg(feature = "preview")]
    pub(super) fn expand_preview_details(&mut self) {
        self.expansion = DetailsExpansion::Expanded;
    }
    pub(crate) fn set_failure(&mut self, failure: Option<Failure>, cx: &mut Context<Self>) {
        self.expansion = failure
            .as_ref()
            .map_or(DetailsExpansion::Collapsed, |failure| {
                failure.kind().details_expansion()
            });
        self.failure = failure;
        self.activity = RecoveryActivity::Idle;
        cx.notify();
    }
    pub(crate) fn set_activity(&mut self, activity: RecoveryActivity, cx: &mut Context<Self>) {
        self.activity = activity;
        cx.notify();
    }
    pub(crate) fn set_format(
        &mut self,
        formatter: Formatter,
        text_scale: TextScale,
        cx: &mut Context<Self>,
    ) {
        if self.formatter != formatter || self.text_scale != text_scale {
            self.formatter = formatter;
            self.text_scale = text_scale;
            cx.notify();
        }
    }
    fn copy_details(&self, cx: &mut Context<Self>) {
        if let Some(failure) = &self.failure {
            cx.write_to_clipboard(ClipboardItem::new_string(
                FailurePresentation::new(failure, self.formatter).copy_text(),
            ));
        }
    }
    fn emit_action(&self, action: FailureAction, cx: &mut Context<Self>) {
        if action == FailureAction::CopyDetails {
            self.copy_details(cx);
        } else if self.activity == RecoveryActivity::Idle || action == FailureAction::Exit {
            cx.emit(action);
        }
    }
    fn actions(
        &self,
        presentation: &FailurePresentation,
        ui: &Widgets<'_>,
        cx: &Context<Self>,
    ) -> AnyElement {
        let mut row = div()
            .flex()
            .items_center()
            .flex_wrap()
            .gap(ui.metrics.space.s)
            .mt(ui.metrics.space.s);
        let busy = self.activity == RecoveryActivity::StartingCore;
        for (index, &action) in presentation.actions.iter().enumerate() {
            if busy && index == 0 && action != FailureAction::Exit {
                row = row.child(
                    div()
                        .flex()
                        .items_center()
                        .justify_center()
                        .gap(ui.metrics.space.s)
                        .px(ui.metrics.space.m)
                        .min_h(ui.metrics.density(Density::Standard).control_height)
                        .rounded(ui.metrics.radius.control)
                        .bg(ui.palette.accent_fill_disabled)
                        .text_color(ui.palette.text_on_accent)
                        .ramp(ui, Ramp::Body)
                        .child(ui.ring(RingSize::Small, RingTone::OnAccent))
                        .child(self.formatter.text(Msg::FailureStarting)),
                );
                continue;
            }
            let mut button = self.action_button(
                ui,
                action,
                if index == 0 {
                    ActionEmphasis::Primary
                } else {
                    ActionEmphasis::Secondary
                },
            );
            if !busy || action == FailureAction::Exit {
                button = button
                    .on_click(cx.listener(move |this, _, _, cx| this.emit_action(action, cx)));
            }
            row = row.child(button);
        }
        row.into_any_element()
    }

    fn heading(
        &self,
        failure: &Failure,
        presentation: &FailurePresentation,
        ui: &Widgets<'_>,
        cx: &Context<Self>,
    ) -> AnyElement {
        let recoverable = failure.severity() == Severity::Recoverable;
        let foreground = if recoverable {
            ui.palette.status_caution
        } else {
            ui.palette.text_secondary
        };
        let background = if recoverable {
            ui.palette.status_caution_bg
        } else {
            ui.palette.fill_card_secondary
        };
        let icon = if recoverable {
            ui.variant_icon(
                IconName::TriangleAlert,
                Density::Standard,
                foreground,
                IconVariant::Selected,
            )
        } else {
            Icon::default()
                .path(AppAssets::status_path(Severity::Unrecoverable))
                .size(ui.metrics.density(Density::Standard).icon_size)
                .text_color(foreground)
        };
        div()
            .flex()
            .items_start()
            .gap(ui.metrics.space.l)
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_center()
                    .flex_shrink_0()
                    .size(ui.metrics.failure.tile_size)
                    .rounded_full()
                    .bg(background)
                    .border(ui.metrics.layout.divider)
                    .border_color(ui.palette.stroke_divider)
                    .child(icon),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_w(px(0.))
                    .gap(ui.metrics.space.s)
                    .child(div().flex().child(ui.chip(
                        if recoverable {
                            ChipTone::Caution
                        } else {
                            ChipTone::Neutral
                        },
                        self.formatter.text(if recoverable {
                            Msg::FailureRecoverable
                        } else {
                            Msg::FailureUnrecoverable
                        }),
                    )))
                    .child(
                        div()
                            .ramp(ui, Ramp::Subtitle)
                            .whitespace_normal()
                            .child(presentation.title.clone()),
                    )
                    .child(
                        div()
                            .ramp(ui, Ramp::Body)
                            .text_color(ui.palette.text_secondary)
                            .whitespace_normal()
                            .child(presentation.message.clone()),
                    )
                    .child(self.actions(presentation, ui, cx)),
            )
            .into_any_element()
    }

    fn card(
        &self,
        failure: &Failure,
        ui: &Widgets<'_>,
        window: &Window,
        cx: &Context<Self>,
    ) -> Div {
        let presentation = FailurePresentation::new(failure, self.formatter);
        let expanded = self.expansion == DetailsExpansion::Expanded;
        let mut card = ui
            .card()
            .w(ui.metrics.failure.card_width)
            .max_w_full()
            .flex()
            .flex_col()
            .flex_shrink_0()
            .m_auto()
            .p(ui.metrics.space.xxl)
            .gap(ui.metrics.rhythm.card_inner_gap)
            .child(self.heading(failure, &presentation, ui, cx))
            .child(
                div()
                    .h(ui.metrics.layout.divider)
                    .flex_shrink_0()
                    .bg(ui.palette.stroke_divider)
                    .my(ui.metrics.space.xs),
            )
            .child(
                ui.subtle_button(
                    "toggle-error-details",
                    Density::Standard,
                    ButtonContent::Label(self.formatter.text(Msg::FailureDetails)),
                )
                .w_full()
                .justify_between()
                .child(ui.icon(
                    if expanded {
                        IconName::ChevronUp
                    } else {
                        IconName::ChevronDown
                    },
                    Density::Compact,
                    ui.palette.text_primary,
                ))
                .on_click(cx.listener(|this, _, _, cx| {
                    this.expansion.toggle();
                    cx.notify();
                })),
            );
        if expanded {
            card = card.child(self.details(presentation.details, ui, window, cx));
        }
        card
    }
    fn restore_command(
        &self,
        command: String,
        index: usize,
        ui: &Widgets<'_>,
        cx: &Context<Self>,
    ) -> AnyElement {
        let space = &ui.metrics.space;
        let copied = command.clone();
        div()
            .flex()
            .flex_col()
            .gap(space.xs)
            .child(
                div()
                    .ramp(ui, Ramp::Caption)
                    .text_color(ui.palette.text_secondary)
                    .child(self.formatter.text(Msg::FailureRestoreCommand)),
            )
            .child(
                div()
                    .flex()
                    .items_start()
                    .gap(space.s)
                    .p(space.s)
                    .pl(space.m)
                    .bg(ui.palette.fill_card_secondary)
                    .border(ui.metrics.layout.divider)
                    .border_color(ui.palette.stroke_divider)
                    .rounded(ui.metrics.radius.control)
                    .child(
                        div()
                            .flex_1()
                            .min_w(px(0.))
                            .ramp(ui, Ramp::Caption)
                            .line_height(
                                ui.metrics.failure.command_line_height * ui.text_scale.for_gpui(),
                            )
                            .font(ui.mono_font())
                            .whitespace_normal()
                            .child(command),
                    )
                    .child(
                        ui.icon_button(
                            ("copy-restore-command", index),
                            Density::Compact,
                            IconName::Copy,
                            self.formatter.text(Msg::FailureCopyCommand),
                            super::widgets::ControlState::Rest,
                        )
                        .flex_shrink_0()
                        .px(space.s)
                        .ramp(ui, Ramp::Caption)
                        .on_click(cx.listener(move |_, _, _, cx| {
                            cx.write_to_clipboard(ClipboardItem::new_string(copied.clone()))
                        })),
                    ),
            )
            .into_any_element()
    }
    fn details(
        &self,
        lines: Vec<DetailLine>,
        ui: &Widgets<'_>,
        _window: &Window,
        cx: &Context<Self>,
    ) -> Div {
        let space = &ui.metrics.space;
        let mut body = div().flex().flex_col().gap(space.m);
        for (index, group) in DetailLine::grouped(lines).into_iter().enumerate() {
            match group {
                DetailGroup::Values(values) => {
                    body = body.child(div().flex().flex_col().gap(space.xs).children(
                        values.into_iter().map(|value| {
                            div()
                                .flex()
                                .items_start()
                                .flex_wrap()
                                .gap(space.m)
                                .ramp(ui, Ramp::Caption)
                                .child(
                                    div()
                                        .min_w(ui.metrics.components.kv_key_width)
                                        .flex_shrink_0()
                                        .text_color(ui.palette.text_secondary)
                                        .child(value.label),
                                )
                                .child(
                                    div()
                                        .flex_grow(1.)
                                        .flex_basis(ui.metrics.components.kv_value_width)
                                        .min_w(px(0.))
                                        .font(ui.mono_font())
                                        .whitespace_normal()
                                        .child(value.value),
                                )
                        }),
                    ));
                }
                DetailGroup::Text(text) => {
                    body = body.child(
                        div()
                            .ramp(ui, Ramp::Caption)
                            .text_color(ui.palette.text_secondary)
                            .whitespace_normal()
                            .child(text),
                    );
                }
                DetailGroup::Command(command) => {
                    body = body.child(self.restore_command(command, index, ui, cx));
                }
            }
        }
        body.child(
            div().flex().child(
                ui.button(
                    "copy-error-footer",
                    Density::Compact,
                    ButtonContent::IconLabel(
                        IconName::Copy,
                        self.formatter.text(Msg::FailureCopyDetails),
                    ),
                )
                .on_click(cx.listener(|this, _, _, cx| this.copy_details(cx))),
            ),
        )
    }
}
impl Render for FailureScreen {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let tokens = super::system_theme::SystemTheme::tokens(cx);
        let ui = Widgets::new(&tokens, cx.theme().mode, self.text_scale);
        let content = match &self.failure {
            Some(failure) => self.card(failure, &ui, window, cx),
            None => div()
                .flex()
                .flex_col()
                .items_center()
                .gap(ui.metrics.space.l)
                .m_auto()
                .flex_shrink_0()
                .child(
                    Icon::default()
                        .path(AppAssets::brand_mark_path(BrandMarkSize::Display))
                        .size(ui.metrics.failure.tile_size)
                        .text_color(ui.palette.text_primary),
                )
                .child(ui.ring(RingSize::Large, RingTone::Accent))
                .child(
                    div()
                        .ramp(&ui, Ramp::Body)
                        .text_color(ui.palette.text_secondary)
                        .child(self.formatter.text(Msg::LinkConnecting)),
                ),
        };
        div()
            .id("error-stage")
            .flex()
            .flex_col()
            .size_full()
            .min_h(px(0.))
            .px(ui.metrics.space.xxl)
            .py(ui.metrics.failure.tile_size)
            .child(content)
            .overflow_y_scrollbar()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::runtime::ThemeBundle;
    use quartz_i18n::Language;

    #[test]
    fn failure_actions_build_in_idle_and_starting_states_without_a_window() {
        let theme = ThemeBundle::embedded().expect("embedded theme");
        let tokens = theme.tokens();
        let mut screen =
            FailureScreen::new(None, Formatter::new(Language::English), TextScale::UNSCALED);
        for mode in [
            gpui_kit::component::ThemeMode::Light,
            gpui_kit::component::ThemeMode::Dark,
        ] {
            let ui = Widgets::new(&tokens, mode, TextScale::UNSCALED);
            for activity in [RecoveryActivity::Idle, RecoveryActivity::StartingCore] {
                screen.activity = activity;
                for emphasis in [ActionEmphasis::Primary, ActionEmphasis::Secondary] {
                    for action in [
                        FailureAction::StartCore,
                        FailureAction::RetryConnection,
                        FailureAction::RetryStartCore,
                        FailureAction::CopyDetails,
                        FailureAction::Exit,
                    ] {
                        drop(screen.action_button(&ui, action, emphasis));
                    }
                }
            }
        }
    }
}
