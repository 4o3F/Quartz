//! Pending away intervals and their annotation actions.

use crate::format::today::TodayFormat;
#[cfg(any(test, feature = "preview"))]
use crate::model::PendingAwaySpan;

use crate::{
    app::{
        metrics::{Density, Ramp},
        shell::pages::today::{TodayScreen, view::TodayMenu},
        widgets::{ButtonContent, RampExt as _, Widgets},
    },
    format::Msg,
    model::{MainBlock, StateKind},
};
use gpui_kit::{
    Context, InteractiveElement as _, IntoElement, ParentElement as _, Styled as _,
    assets::IconName, div, px,
};

impl TodayScreen {
    pub(in crate::app::shell) fn render_pending(
        &self,
        ui: &Widgets<'_>,
        cx: &Context<Self>,
    ) -> Option<impl IntoElement> {
        let shell_formatter = self.context.env.read(cx).formatter;

        let mut pending = self.state.day.pending_ranges().to_vec();
        #[cfg(any(test, feature = "preview"))]
        if matches!(
            self.state.day.source(),
            crate::app::shell::DaySource::Fixture
        ) {
            pending = self
                .state
                .day
                .main_track()
                .iter()
                .filter_map(|block| match block {
                    MainBlock::State(state)
                        if matches!(state.kind, StateKind::Idle { .. } | StateKind::Locked) =>
                    {
                        Some(PendingAwaySpan {
                            span: state.span,
                            duration: state.span.duration(),
                        })
                    }
                    _ => None,
                })
                .collect();
        }
        if pending.is_empty() {
            return None;
        }
        pending.sort_by_key(|range| std::cmp::Reverse(range.span.start()));
        Some(
            ui.card()
                .flex()
                .flex_col()
                .gap(ui.metrics.space.s)
                .p(ui.metrics.space.l)
                .child(
                    div()
                        .ramp(ui, Ramp::BodyStrong)
                        .child(shell_formatter.text(Msg::PendingTitle)),
                )
                .child(
                    div()
                        .ramp(ui, Ramp::Caption)
                        .text_color(ui.palette.text_secondary)
                        .child(shell_formatter.text(Msg::PendingDescription)),
                )
                .children(pending.into_iter().enumerate().map(|(index, range)| {
                    let busy = self.state.day.utc_range(range.span).is_some_and(|range| {
                        self.data
                            .live
                            .as_ref()
                            .is_some_and(|live| live.actions.contains(range))
                    });
                    let kind = self
                        .state
                        .day
                        .main_track()
                        .iter()
                        .find_map(|block| match block {
                            MainBlock::State(state) if state.span == range.span => Some(state.kind),
                            _ => None,
                        })
                        .unwrap_or(StateKind::Locked);
                    let caption = format!(
                        "{} · {}",
                        shell_formatter.duration(range.duration),
                        shell_formatter.state_name(kind)
                    );
                    div()
                        .id(("pending-away", index))
                        .flex()
                        .flex_wrap()
                        .items_center()
                        .gap(ui.metrics.space.s)
                        .py(ui.metrics.space.xs)
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .flex_1()
                                .min_w(px(120.))
                                .child(div().tabular_figures().child(format!(
                                    "{} – {}",
                                    self.clock_label(range.span.start(), cx),
                                    self.clock_label(range.span.end(), cx)
                                )))
                                .child(
                                    div()
                                        .ramp(ui, Ramp::Caption)
                                        .text_color(ui.palette.text_secondary)
                                        .child(caption),
                                ),
                        )
                        .child(
                            div()
                                .flex()
                                .flex_wrap()
                                .items_center()
                                .gap(ui.metrics.space.xs)
                                .children(
                                    [
                                        (Msg::PendingRest, crate::link::AwayAction::Rest),
                                        (Msg::PendingMeeting, crate::link::AwayAction::Meeting),
                                        (Msg::PendingReading, crate::link::AwayAction::Reading),
                                    ]
                                    .into_iter()
                                    .enumerate()
                                    .map(
                                        |(action_index, (message, action))| {
                                            let label =
                                                ButtonContent::Label(shell_formatter.text(message));
                                            let button = if busy {
                                                ui.disabled_button(
                                                    format!("pending-{index}-{action_index}"),
                                                    Density::Compact,
                                                    label,
                                                )
                                            } else {
                                                ui.button(
                                                    format!("pending-{index}-{action_index}"),
                                                    Density::Compact,
                                                    label,
                                                )
                                            };
                                            button.on_click(cx.listener(move |this, _, _, cx| {
                                                this.annotate(action, range, cx)
                                            }))
                                        },
                                    ),
                                )
                                .child(
                                    ui.button(
                                        format!("pending-more-{index}"),
                                        Density::Compact,
                                        ButtonContent::Icon(IconName::Ellipsis),
                                    )
                                    .on_click(cx.listener(
                                        move |this, _, window, cx| {
                                            this.state.today_menu = Some(TodayMenu::Away {
                                                range,
                                                position: window.mouse_position(),
                                            });
                                            cx.notify();
                                        },
                                    )),
                                ),
                        )
                })),
        )
    }
}
