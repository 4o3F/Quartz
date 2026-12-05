use super::TodayScreen;
use crate::{
    app::{
        shell::{LaneMode, RangeChoice},
        widgets::{ControlState, MenuItem, Widgets},
    },
    format::{Arg, Msg},
};
use gpui_kit::{
    AnyElement, Context, InteractiveElement as _, IntoElement as _, ParentElement as _,
    Styled as _, Window, anchored, prelude::FluentBuilder as _, px,
};

impl TodayScreen {
    pub(in crate::app::shell) fn classify_details(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(range) = self.state.panels.selected_segment_utc_range() {
            let domain = self
                .state
                .panels
                .selected_classification_domain(&self.state.day)
                .map(str::to_owned);
            self.open_classify_menu(range, window.mouse_position(), domain.as_deref(), cx);
        }
    }

    pub(in crate::app::shell) fn render_today_menu(
        &self,
        ui: &Widgets<'_>,
        cx: &Context<Self>,
    ) -> Option<AnyElement> {
        let shell_formatter = self.context.env.read(cx).formatter;

        use crate::app::shell::pages::today::view::TodayMenu;
        let menu = self.state.today_menu.as_ref()?;
        let (position, items) = match menu {
            TodayMenu::View(position) => (
                *position,
                vec![
                    Msg::TimelineLanesApps,
                    Msg::TimelineLanesCategory,
                    Msg::TimelineFullDay,
                    Msg::TimelineFitActivity,
                ],
            ),
            TodayMenu::Details(position) => {
                (*position, vec![Msg::DetailsPrivacy, Msg::DetailsDelete])
            }
            TodayMenu::Away { position, .. } => {
                (*position, vec![Msg::PendingDismiss, Msg::PendingOther])
            }
            TodayMenu::Website { position, .. } => {
                (*position, vec![Msg::TimelineClassifyCreateDomainRule])
            }
        };

        Some(
            anchored()
                .position(position)
                .snap_to_window_with_margin(ui.metrics.space.s)
                .child(
                    ui.menu()
                        .id("today-action-menu")
                        .w(px(240.))
                        .occlude()
                        .on_mouse_down_out(cx.listener(
                            |this, _: &gpui_kit::MouseDownEvent, _, cx| {
                                this.state.today_menu = None;
                                cx.notify();
                            },
                        ))
                        .children(items.into_iter().enumerate().map(|(i, label)| {
                            let label = if let TodayMenu::Website { domain, .. } = menu {
                                shell_formatter.text_with(label, &[Arg::Name.with(domain)])
                            } else {
                                shell_formatter.text(label)
                            };
                            let unavailable = matches!(menu, TodayMenu::Details(_))
                                && (self
                                    .state
                                    .panels
                                    .selected_details_subject(&self.state.day)
                                    .is_none()
                                    || (i == 1 && !self.can_delete_related()));
                            let check = match menu {
                                TodayMenu::View(_) if i < 2 => Some(
                                    (i == 0)
                                        == (self.state.timeline.lanes() == LaneMode::Swimlanes),
                                ),
                                _ => None,
                            };
                            let action_menu = menu.clone();
                            ui.menu_item(
                                format!("today-menu-{i}"),
                                MenuItem {
                                    label: &label,
                                    check,
                                    state: if unavailable {
                                        ControlState::Disabled
                                    } else {
                                        ControlState::Rest
                                    },
                                    ..Default::default()
                                },
                            )
                            .on_click(cx.listener(
                                move |this, _, window, cx| {
                                    this.state.today_menu = None;
                                    match &action_menu {
                                        TodayMenu::View(_) => match i {
                                            0 => this.set_lanes(LaneMode::Swimlanes, cx),
                                            1 => this.set_lanes(LaneMode::CategoryOnly, cx),
                                            2 => {
                                                if this.state.timeline.range()
                                                    != RangeChoice::FullDay
                                                {
                                                    this.toggle_full_day(cx);
                                                }
                                            }
                                            _ => {
                                                this.state
                                                    .timeline
                                                    .set_range(RangeChoice::Activity);
                                                this.state.timeline.clear_drag();
                                                this.state.timeline.clear_selected_range();
                                                cx.notify();
                                            }
                                        },
                                        TodayMenu::Away { range, .. } => {
                                            if i == 0 {
                                                this.annotate(
                                                    crate::link::AwayAction::Ignore,
                                                    *range,
                                                    cx,
                                                );
                                            } else if let Some(range) =
                                                this.state.day.utc_range(range.span)
                                            {
                                                this.open_create_annotation_range(
                                                    range, None, window, cx,
                                                );
                                            }
                                        }
                                        TodayMenu::Details(_) => {
                                            if i == 0 {
                                                this.create_details_privacy_rule(cx);
                                            } else {
                                                this.request_delete_related(cx);
                                            }
                                        }
                                        TodayMenu::Website { domain, .. } => {
                                            this.create_domain_classification_rule(domain, cx);
                                        }
                                    }
                                    cx.notify();
                                },
                            ))
                        }))
                        .when(
                            matches!(menu, TodayMenu::Details(_)) && !self.can_delete_related(),
                            |body| {
                                body.child(
                                    ui.menu_header(
                                        &shell_formatter.text(
                                            if self
                                                .state
                                                .panels
                                                .selected_details_subject(&self.state.day)
                                                .is_some()
                                            {
                                                Msg::TodayDetailsDeleteFinishedOnly
                                            } else {
                                                Msg::TodayDetailsSelectSegment
                                            },
                                        ),
                                    ),
                                )
                            },
                        ),
                )
                .into_any_element(),
        )
    }
}
