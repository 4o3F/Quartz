//! Controls shared by the details sidebar.

#[cfg(any(test, feature = "preview"))]
mod fixture;

use gpui_kit::{Context, Div, ParentElement as _, Styled as _, assets::IconName, div};

use super::AppShell;
use crate::{
    app::{
        metrics::Density,
        widgets::{ButtonContent, Widgets},
    },
    format::Msg,
    layout::ColumnRange,
};

/// Width bounds of the common-title duration column.
pub(super) const TITLE_VALUE_RANGE: ColumnRange = ColumnRange::new(32., 96.);

impl AppShell {
    pub(super) fn details_actions(&self, ui: &Widgets<'_>, cx: &Context<Self>) -> Div {
        div()
            .flex()
            .items_center()
            .gap(ui.metrics.space.s)
            .child(
                ui.button(
                    "details-more",
                    Density::Standard,
                    ButtonContent::Icon(IconName::Ellipsis),
                )
                .on_click(cx.listener(|this, _, window, cx| {
                    this.today_screen.today_menu =
                        Some(super::today::TodayMenu::Details(window.mouse_position()));
                    cx.notify();
                })),
            )
            .child(div().flex_1())
            .child(
                ui.accent_button(
                    "details-classify",
                    Density::Standard,
                    ButtonContent::Label(self.formatter.text(Msg::DetailsClassify)),
                )
                .child(ui.icon(
                    IconName::ChevronDown,
                    Density::Compact,
                    ui.palette.text_on_accent,
                ))
                .on_click(cx.listener(|this, _, window, cx| {
                    this.classify_details(window, cx);
                })),
            )
    }

    pub(super) fn section(&self, ui: &Widgets<'_>, title: Msg, content: Div) -> Div {
        ui.panel_section(Some(self.formatter.text(title)), None)
            .child(content)
    }
}
