//! Controls shared by the details sidebar.

#[cfg(any(test, feature = "preview"))]
mod fixture;

use gpui_kit::{Context, Div, ParentElement as _, Styled as _, assets::IconName, div};

use crate::{
    app::{
        metrics::Density,
        shell::pages::today::TodayScreen,
        widgets::{ButtonContent, Widgets},
    },
    format::Msg,
    layout::ColumnRange,
};

/// Width bounds of the common-title duration column.
pub(in crate::app::shell) const TITLE_VALUE_RANGE: ColumnRange = ColumnRange::new(32., 96.);

impl TodayScreen {
    pub(in crate::app::shell) fn details_actions(
        &self,
        ui: &Widgets<'_>,
        cx: &Context<Self>,
    ) -> Div {
        let shell_formatter = self.context.env.read(cx).formatter;
        // Without a segment range there is nothing to categorize in place, so offer a rule for the
        // selected app instead.
        let rule = self
            .state
            .panels
            .selected_segment_utc_range()
            .is_none()
            .then(|| self.state.panels.selected_rule_prefill(&self.state.day))
            .flatten();

        let primary = match rule {
            Some(prefill) => ui
                .accent_button(
                    "details-create-rule",
                    Density::Standard,
                    ButtonContent::Label(shell_formatter.text(Msg::DetailsCreateRule)),
                )
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.create_classification_rule(prefill.clone(), cx);
                })),
            None => ui
                .accent_button(
                    "details-classify",
                    Density::Standard,
                    ButtonContent::Label(shell_formatter.text(Msg::DetailsClassify)),
                )
                .child(ui.icon(
                    IconName::ChevronDown,
                    Density::Compact,
                    ui.palette.text_on_accent,
                ))
                .on_click(cx.listener(|this, _, window, cx| {
                    this.classify_details(window, cx);
                })),
        };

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
                    this.state.today_menu =
                        Some(crate::app::shell::pages::today::view::TodayMenu::Details(
                            window.mouse_position(),
                        ));
                    cx.notify();
                })),
            )
            .child(div().flex_1())
            .child(primary)
    }

    pub(in crate::app::shell) fn section(
        &self,
        ui: &Widgets<'_>,
        title: Msg,
        content: Div,
        cx: &gpui_kit::App,
    ) -> Div {
        let shell_formatter = self.context.env.read(cx).formatter;

        ui.panel_section(Some(shell_formatter.text(title)), None)
            .child(content)
    }
}
