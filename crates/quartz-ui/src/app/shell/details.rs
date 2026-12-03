//! Details sidebar (07 section 8): subject header, selected interval, 7-day bars, common titles,
//! explanation tree and actions.

use gpui_kit::{
    ClickEvent, Context, Div, FontWeight, InteractiveElement as _, IntoElement as _,
    ParentElement as _, Stateful, StatefulInteractiveElement as _, Styled as _, assets::IconName,
    div, px, relative,
};

use super::AppShell;
use crate::{
    app::{
        measure::TextMeasure,
        metrics::{Density, Ramp},
        widgets::{ButtonContent, PROPORTION_BAR_MIN_WIDTH, RampExt as _, Widgets},
    },
    format::{Arg, Msg, SourceText},
    layout::{ColumnRange, PanelPlacement},
    model::{BarDay, CategoryColor, Details, Explanation, Share},
};

/// Height of the 7-day chart.
const WEEK_CHART_HEIGHT: f32 = 56.;
/// Rows of the common titles list.
const TITLE_ROWS: usize = 4;
/// Smallest height of one common title row; it grows with the text.
const TITLE_ROW_HEIGHT: f32 = 28.;
/// Height of a title's proportion bar.
const TITLE_BAR_HEIGHT: f32 = 4.;
/// The duration column of the common titles: at least a short duration, at most a long one
/// (11 section 5.6).
pub(super) const TITLE_VALUE_RANGE: ColumnRange = ColumnRange::new(32., 96.);

impl AppShell {
    /// The panel; `placement` decides whether it takes width from the main area or floats over it.
    pub(super) fn render_details(
        &self,
        ui: &Widgets<'_>,
        measure: &TextMeasure<'_>,
        details: &Details,
        placement: PanelPlacement,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let category = self.today_screen.day.category(details.category).color;
        let body = ui
            .panel_content("details-scroll")
            .track_scroll(&self.today_screen.details_scroll)
            .child(self.section(ui, Msg::DetailsWeek, self.week_chart(ui, details, category)))
            .child(self.detail_segments(ui, details, cx))
            .child(self.section(
                ui,
                Msg::DetailsTitles,
                self.titles(ui, measure, details, category),
            ))
            .child(
                ui.panel_section(
                    Some(self.formatter.text_with(
                        Msg::DetailsWhyCategory,
                        &[Arg::Name.with(&self.formatter.category_name(
                            &self.today_screen.day.category(details.category).name,
                        ))],
                    )),
                    None,
                )
                .child(self.explanation(ui, details.explanation.as_ref())),
            );
        ui.panel(
            "details-panel",
            placement,
            self.details_header(ui, details, cx),
            body,
            Some(self.details_actions(ui, cx).into_any_element()),
        )
        .track_focus(&self.panel_focus)
        .on_key_down(cx.listener(|this, event, window, cx| {
            this.dismiss_overlay_on_escape(event, window, cx);
        }))
    }

    fn details_header(&self, ui: &Widgets<'_>, details: &Details, cx: &mut Context<Self>) -> Div {
        let app = self.today_screen.day.app(details.app);
        ui.panel_head(
            crate::app::widgets::HeaderOptions {
                title: &app.name,
                description: Some(&format!(
                    "{} · {} {}",
                    app.exe,
                    self.formatter.text(Msg::DetailsToday),
                    self.formatter.duration(
                        details
                            .week
                            .last()
                            .map_or(std::time::Duration::ZERO, |day| day.total)
                    )
                )),
                meta: None,
            },
            None,
            Some(
                self.application_icon(
                    ui,
                    self.today_screen.day.protocol_app(app.id),
                    app.glyph.into(),
                    Density::Standard,
                    ui.palette.text_primary,
                )
                .into_any_element(),
            ),
            None,
            ui.icon_button(
                "details-close",
                Density::Standard,
                IconName::Close,
                self.formatter.text(Msg::SelfregClose),
                crate::app::widgets::ControlState::Rest,
            )
            .on_click(
                cx.listener(|this, _: &ClickEvent, window, cx| this.close_side_panel(window, cx)),
            ),
        )
    }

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

    fn detail_segments(&self, ui: &Widgets<'_>, details: &Details, cx: &Context<Self>) -> Div {
        let segments: Vec<_> = self
            .today_screen
            .day
            .lanes()
            .iter()
            .filter(|lane| lane.app == details.app)
            .flat_map(|lane| self.today_screen.day.lane_segments(lane))
            .collect();
        ui.panel_section(
            Some(self.formatter.text(Msg::DetailsIntervals)),
            Some(
                div()
                    .ramp(ui, Ramp::Caption)
                    .text_color(ui.palette.text_secondary)
                    .child(self.formatter.text_with(
                        Msg::DetailsSegmentCount,
                        &[Arg::Count.with(&segments.len().to_string())],
                    ))
                    .into_any_element(),
            ),
        )
        .children(segments.into_iter().take(4).map(|segment| {
            let id = segment.id;
            let category = self.today_screen.day.category(segment.category);
            div()
                .id(("detail-segment", id.get()))
                .flex()
                .flex_col()
                .gap(ui.metrics.space.xxs)
                .py(ui.metrics.space.xs)
                .cursor_pointer()
                .hover(ui.subtle_hover())
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.select(crate::model::DetailsSubject::Segment(id), window, cx)
                }))
                .child(
                    div()
                        .flex()
                        .justify_between()
                        .gap(ui.metrics.space.s)
                        .tabular_figures()
                        .child(format!(
                            "{} – {}",
                            self.clock_label(segment.span.start()),
                            self.clock_label(segment.span.end())
                        ))
                        .child(
                            div()
                                .text_color(ui.palette.text_secondary)
                                .child(self.formatter.duration(segment.duration())),
                        ),
                )
                .child(
                    div()
                        .ramp(ui, Ramp::Caption)
                        .text_color(ui.palette.text_secondary)
                        .truncate()
                        .child(segment.title.clone()),
                )
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(ui.metrics.space.xs)
                        .ramp(ui, Ramp::Caption)
                        .text_color(ui.palette.text_tertiary)
                        .child(ui.category_mark(
                            ui.swatch(ui.palette.category(category.color)),
                            category.color,
                        ))
                        .child(format!(
                            "{} · {}",
                            self.formatter.category_name(&category.name),
                            self.formatter.classification(
                                &self.today_screen.day,
                                &segment.source,
                                SourceText::Short
                            )
                        )),
                )
        }))
        .child(
            div()
                .ramp(ui, Ramp::Caption)
                .text_color(ui.palette.text_secondary)
                .child(self.formatter.text(Msg::DetailsMergedHint)),
        )
    }

    fn mini_bar_weekday(&self, weekday: jiff::civil::Weekday) -> String {
        if self.formatter.language() == quartz_i18n::Language::SimplifiedChinese {
            match weekday {
                jiff::civil::Weekday::Monday => "一",
                jiff::civil::Weekday::Tuesday => "二",
                jiff::civil::Weekday::Wednesday => "三",
                jiff::civil::Weekday::Thursday => "四",
                jiff::civil::Weekday::Friday => "五",
                jiff::civil::Weekday::Saturday => "六",
                jiff::civil::Weekday::Sunday => "日",
            }
            .into()
        } else {
            self.formatter.weekday(weekday)
        }
    }

    fn week_chart(&self, ui: &Widgets<'_>, details: &Details, category: CategoryColor) -> Div {
        let palette = ui.palette;
        let longest = details
            .week
            .iter()
            .map(|bar| bar.total)
            .max()
            .unwrap_or_default();
        let bars = div()
            .flex()
            .flex_row()
            .items_end()
            .h(px(WEEK_CHART_HEIGHT))
            .children(details.week.iter().map(|day| {
                let height = Share::of(day.total, longest).fraction() * WEEK_CHART_HEIGHT;
                div()
                    .flex()
                    .flex_1()
                    .min_w(px(0.))
                    .items_end()
                    .h_full()
                    .px(ui.metrics.space.xs)
                    .child(
                        ui.category_mark(
                            div()
                                .w_full()
                                .h(px(height))
                                .rounded_t(ui.metrics.timeline.block_radius),
                            category,
                        )
                        .opacity(if matches!(day.day, BarDay::Today) {
                            1.
                        } else {
                            0.55
                        }),
                    )
            }));
        let labels = div()
            .flex()
            .flex_row()
            .px(ui.metrics.space.s)
            .pt(ui.metrics.space.xs)
            .children(details.week.iter().map(|day| {
                let name = match day.day {
                    BarDay::Earlier(weekday) => self.mini_bar_weekday(weekday),
                    BarDay::Today => self.mini_bar_weekday(self.today_screen.day.date().weekday()),
                };
                let text_color = match day.day {
                    BarDay::Earlier(_) => palette.text_secondary,
                    BarDay::Today => palette.text_primary,
                };
                div()
                    .flex_1()
                    .min_w(px(0.))
                    .overflow_hidden()
                    .px(ui.metrics.space.xxs)
                    .child(ui.axis_label(name, text_color))
            }));
        div()
            .flex()
            .flex_col()
            .min_w(px(0.))
            .child(bars)
            .child(labels)
    }

    fn titles(
        &self,
        ui: &Widgets<'_>,
        measure: &TextMeasure<'_>,
        details: &Details,
        category: CategoryColor,
    ) -> Div {
        let palette = ui.palette;
        let bar_radius = ui.metrics.timeline.block_radius;
        let longest = details
            .titles
            .iter()
            .map(|row| row.total)
            .max()
            .unwrap_or_default();
        let rows = || details.titles.iter().take(TITLE_ROWS);
        let durations: Vec<String> = rows()
            .map(|row| self.formatter.duration(row.total))
            .collect();
        let value_width = TITLE_VALUE_RANGE
            .select(measure.widths(durations.iter().map(String::as_str), Ramp::Caption));
        div()
            .flex()
            .flex_col()
            .min_w(px(0.))
            .gap(ui.metrics.space.xs)
            .children(rows().zip(durations).map(|(row, duration)| {
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(ui.metrics.space.m)
                    .min_h(ui.height_for_text(px(TITLE_ROW_HEIGHT), Ramp::Caption))
                    .child(
                        div()
                            .flex_1()
                            .min_w(px(0.))
                            .overflow_hidden()
                            .whitespace_nowrap()
                            .text_ellipsis()
                            .ramp(ui, Ramp::Caption)
                            .child(row.title.clone()),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w(px(PROPORTION_BAR_MIN_WIDTH))
                            .h(
                                if palette.contrast == crate::app::tokens::ContrastMode::High {
                                    ui.metrics.space.s
                                } else {
                                    px(TITLE_BAR_HEIGHT)
                                },
                            )
                            .rounded(bar_radius)
                            .child(
                                ui.category_mark(
                                    div()
                                        .h_full()
                                        .w(relative(Share::of(row.total, longest).fraction()))
                                        .rounded(bar_radius),
                                    category,
                                ),
                            ),
                    )
                    .child(
                        div()
                            .w(px(value_width))
                            .flex_shrink_0()
                            .flex()
                            .justify_end()
                            .ramp(ui, Ramp::Caption)
                            .tabular_figures()
                            .text_color(palette.text_secondary)
                            .child(
                                div()
                                    .min_w(px(0.))
                                    .overflow_hidden()
                                    .whitespace_nowrap()
                                    .text_ellipsis()
                                    .child(duration),
                            ),
                    )
            }))
    }

    /// The explain tree: rule, rule set, the matched condition with its actual value.
    fn explanation(&self, ui: &Widgets<'_>, explanation: Option<&Explanation>) -> Div {
        let palette = ui.palette;
        let space = &ui.metrics.space;
        let Some(why) = explanation else {
            return div()
                .ramp(ui, Ramp::Caption)
                .text_color(palette.text_secondary)
                .child(self.formatter.text(Msg::DetailsNoRule));
        };
        // Lines under a check icon start where the text beside the icon starts.
        let text_indent = ui.metrics.density(Density::Compact).icon_size + space.s;
        let check = |color| ui.icon(IconName::Check, Density::Compact, color);
        div()
            .flex()
            .flex_col()
            .min_w(px(0.))
            .w_full()
            .gap(space.xs)
            .ramp(ui, Ramp::Caption)
            .child(
                div()
                    .flex()
                    .items_start()
                    .gap(space.s)
                    .child(check(palette.text_secondary))
                    .child(
                        div()
                            .flex_1()
                            .min_w(px(0.))
                            .flex()
                            .flex_wrap()
                            .items_baseline()
                            .gap(space.s)
                            .child(
                                div()
                                    .min_w(px(0.))
                                    .max_w_full()
                                    .whitespace_normal()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .child(self.formatter.text_with(
                                        Msg::DetailsRulePriority,
                                        &[
                                            Arg::Rule.with(&why.rule.name),
                                            Arg::Priority.with(&why.rule.priority.to_string()),
                                        ],
                                    )),
                            )
                            .child(
                                div()
                                    .min_w(px(0.))
                                    .max_w_full()
                                    .whitespace_normal()
                                    .px(space.s)
                                    .rounded(ui.metrics.radius.control)
                                    .bg(palette.status_success_bg)
                                    .text_color(palette.status_success)
                                    .child(self.formatter.text(Msg::DetailsEffective)),
                            ),
                    ),
            )
            .child(
                div()
                    .min_w(px(0.))
                    .w_full()
                    .whitespace_normal()
                    .pl(text_indent)
                    .text_color(palette.text_secondary)
                    .child(
                        self.formatter
                            .text_with(Msg::DetailsRuleSet, &[Arg::Name.with(&why.rule.rule_set)]),
                    ),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .min_w(px(0.))
                    .gap(space.xxs)
                    .ml(text_indent)
                    .pl(space.s)
                    .border_l_1()
                    .border_color(palette.stroke_divider)
                    .child(
                        div()
                            .flex()
                            .min_w(px(0.))
                            .items_start()
                            .gap(space.s)
                            .child(check(palette.status_success))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w(px(0.))
                                    .whitespace_normal()
                                    .font(ui.mono_font())
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .child(self.formatter.rule_condition(&why.rule.condition)),
                            ),
                    )
                    .child(
                        div()
                            .min_w(px(0.))
                            .w_full()
                            .whitespace_normal()
                            .pl(text_indent)
                            .text_color(palette.text_secondary)
                            .child(
                                self.formatter
                                    .text_with(Msg::DetailsActual, &[Arg::Value.with(&why.actual)]),
                            ),
                    ),
            )
            .child(
                div()
                    .min_w(px(0.))
                    .w_full()
                    .whitespace_normal()
                    .text_color(palette.text_secondary)
                    .child(self.formatter.text(Msg::DetailsNoShadowed)),
            )
    }
}
