//! Pending away intervals and their annotation actions.

#[cfg(any(test, feature = "preview"))]
use crate::model::PendingAwaySpan;

use super::{AppShell, today::TodayMenu};
use crate::{
    app::{
        metrics::{Density, Ramp},
        widgets::{ButtonContent, RampExt as _, Widgets},
    },
    format::Msg,
    model::{MainBlock, StateKind},
};
use gpui_kit::{
    Context, InteractiveElement as _, IntoElement, ParentElement as _, Styled as _,
    assets::IconName, div, px,
};

impl AppShell {
    pub(super) fn render_pending(
        &self,
        ui: &Widgets<'_>,
        cx: &Context<Self>,
    ) -> Option<impl IntoElement> {
        let mut pending = self.today_screen.day.pending_ranges().to_vec();
        #[cfg(any(test, feature = "preview"))]
        if matches!(self.today_screen.day.source(), super::DaySource::Fixture) {
            pending = self
                .today_screen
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
                        .child(self.formatter.text(Msg::PendingTitle)),
                )
                .child(
                    div()
                        .ramp(ui, Ramp::Caption)
                        .text_color(ui.palette.text_secondary)
                        .child(self.formatter.text(Msg::PendingDescription)),
                )
                .children(pending.into_iter().enumerate().map(|(index, range)| {
                    let busy = self
                        .today_screen
                        .day
                        .utc_range(range.span)
                        .is_some_and(|range| {
                            self.live
                                .as_ref()
                                .is_some_and(|live| live.actions.contains(range))
                        });
                    let kind = self
                        .today_screen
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
                        self.formatter.duration(range.duration),
                        self.formatter.state_name(kind)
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
                                    self.clock_label(range.span.start()),
                                    self.clock_label(range.span.end())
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
                                                ButtonContent::Label(self.formatter.text(message));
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
                                            this.today_screen.today_menu = Some(TodayMenu::Away {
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
