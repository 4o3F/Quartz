use super::*;
use crate::format::categories::CategoryFormat;
use crate::format::rules::RulesFormat;

impl RuleEditorPanel {
    pub(in crate::app::shell) fn render_preview_state(
        &self,
        view: &RuleEditorView<'_>,
        ui: &Widgets<'_>,
        preview: &PreviewState,
        preview_range: Option<(LocalDate, LocalDate)>,
        cx: &Context<RulesScreen>,
    ) -> Option<Div> {
        let shell_formatter = view.context.env.read(cx).formatter;

        let space = &ui.metrics.space;
        let palette = ui.palette;

        match preview {
            PreviewState::Idle => None,
            PreviewState::Loading(progress) => Some(
                crate::app::shell::progress::query_progress_view(ui, shell_formatter, *progress)
                    .unwrap_or_else(|| {
                        div()
                            .p(space.m)
                            .rounded(ui.metrics.radius.control)
                            .bg(palette.fill_card_secondary)
                            .border_1()
                            .border_color(palette.stroke_card)
                            .ramp(ui, Ramp::Body)
                            .text_color(palette.text_secondary)
                            .child(shell_formatter.text(Msg::RulesPreviewLoading))
                    }),
            ),
            PreviewState::Failed(error) => {
                let colors = ui.info_bar_colors(InfoBarStyle::Critical);
                Some(
                    ui.card()
                        .flex()
                        .flex_row()
                        .items_start()
                        .gap(space.s)
                        .p(space.m)
                        .bg(colors.background)
                        .border_color(colors.border)
                        .text_color(colors.foreground)
                        .child(ui.icon(IconName::TriangleAlert, Density::Compact, colors.icon))
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .gap(space.xxs)
                                .child(div().ramp(ui, Ramp::Body).child(shell_formatter.text(
                                    if error.is_busy() {
                                        Msg::DayBusy
                                    } else {
                                        Msg::RulesPreviewFailed
                                    },
                                )))
                                .child(
                                    div()
                                        .ramp(ui, Ramp::Caption)
                                        .font(ui.mono_font())
                                        .text_color(colors.secondary)
                                        .child(error.code().to_string()),
                                ),
                        ),
                )
            }
            PreviewState::Ready(response) => {
                Some(self.render_preview_results(view, ui, preview_range, response, cx))
            }
        }
    }

    pub(in crate::app::shell::pages::rules) fn render_preview_results(
        &self,
        view: &RuleEditorView<'_>,
        ui: &Widgets<'_>,
        preview_range: Option<(LocalDate, LocalDate)>,
        report: &crate::model::rule_editor::RulePreviewReport,
        cx: &Context<RulesScreen>,
    ) -> Div {
        let shell_formatter = view.context.env.read(cx).formatter;

        let response = report;
        let space = &ui.metrics.space;
        let palette = ui.palette;
        let range_label = match preview_range {
            Some((start, end)) => {
                let last_day = end.yesterday().unwrap_or(end);
                shell_formatter.week_range(start, last_day)
            }
            None => String::new(),
        };

        let before_dur =
            shell_formatter.detail_duration(ms_to_duration(response.totals.before.active_ms));
        let after_dur =
            shell_formatter.detail_duration(ms_to_duration(response.totals.after.active_ms));

        let summary_row = div()
            .flex()
            .flex_wrap()
            .gap_x(space.xxl)
            .gap_y(space.s)
            .children(
                [
                    (
                        shell_formatter.text(Msg::RulesPreviewActive),
                        format!("{before_dur} → {after_dur}"),
                    ),
                    (
                        shell_formatter.text(Msg::RulesPreviewDocuments),
                        response.document_change_count.to_string(),
                    ),
                    (
                        shell_formatter.text(Msg::RulesPreviewHidden),
                        response.further_hidden_count.to_string(),
                    ),
                ]
                .into_iter()
                .map(|(label, value)| {
                    div()
                        .flex()
                        .flex_col()
                        .child(
                            div()
                                .ramp(ui, Ramp::Caption)
                                .text_color(palette.text_secondary)
                                .child(label),
                        )
                        .child(div().ramp(ui, Ramp::Body).tabular_figures().child(value))
                }),
            );
        let category_rows = self.render_preview_category_totals(view, ui, response, cx);
        let rules_block = self.render_preview_rules(view, ui, &response.rules, cx);
        let samples_block = report.samples.as_ref().map(|samples| {
            self.render_preview_samples(view, ui, &samples.rows, samples.truncated, cx)
        });

        div()
            .flex()
            .flex_col()
            .gap(space.m)
            .p(space.m)
            .rounded(ui.metrics.radius.control)
            .bg(palette.fill_card_secondary)
            .border_1()
            .border_color(palette.stroke_card)
            .child(
                div()
                    .ramp(ui, Ramp::BodyStrong)
                    .text_color(palette.text_primary)
                    .child(
                        shell_formatter
                            .text_with(Msg::RulesPreviewHeading, &[Arg::Range.with(&range_label)]),
                    ),
            )
            .child(
                div()
                    .ramp(ui, Ramp::Caption)
                    .text_color(palette.text_tertiary)
                    .child(shell_formatter.text(Msg::RulesPreviewUnsaved)),
            )
            .child(summary_row)
            .children(category_rows)
            .child(rules_block)
            .children(samples_block)
    }

    pub(in crate::app::shell::pages::rules) fn render_preview_category_totals(
        &self,
        view: &RuleEditorView<'_>,
        ui: &Widgets<'_>,
        response: &crate::model::rule_editor::RulePreviewReport,
        cx: &Context<RulesScreen>,
    ) -> Option<Div> {
        let shell_formatter = view.context.env.read(cx).formatter;

        let mut totals: BTreeMap<String, (i64, i64)> = BTreeMap::new();
        let mut order = Vec::new();
        for (before, ranks) in [
            (true, &response.totals.before.categories),
            (false, &response.totals.after.categories),
        ] {
            for rank in ranks {
                let name = shell_formatter.preview_category_ref(&rank.category);
                if !totals.contains_key(&name) {
                    order.push(name.clone());
                }
                let total = totals.entry(name).or_default();
                if before {
                    total.0 += rank.active_ms;
                } else {
                    total.1 += rank.active_ms;
                }
            }
        }
        if totals.is_empty() {
            return None;
        }
        let space = &ui.metrics.space;
        Some(
            div()
                .flex()
                .flex_col()
                .gap(space.xs)
                .child(
                    div()
                        .ramp(ui, Ramp::Caption)
                        .text_color(ui.palette.text_secondary)
                        .child(shell_formatter.text(Msg::RulesPreviewCategoriesHeading)),
                )
                .children(order.into_iter().filter_map(|name| {
                    let (before, after) = totals.remove(&name)?;
                    let color = view
                        .categories
                        .read(cx)
                        .model()
                        .categories()
                        .and_then(|catalog| {
                            catalog.items().iter().find(|item| {
                                shell_formatter.category_name(&item.display_name) == name
                            })
                        })
                        .map(|item| item.color);
                    let difference = after - before;
                    let delta = format!(
                        "{}{}",
                        if difference < 0 { "−" } else { "+" },
                        shell_formatter
                            .detail_duration(ms_to_duration(difference.saturating_abs()))
                    );
                    Some(
                        div()
                            .flex()
                            .items_center()
                            .gap(space.m)
                            .ramp(ui, Ramp::Body)
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(space.xs)
                                    .px(space.xs)
                                    .rounded(ui.metrics.radius.control)
                                    .bg(ui.palette.fill_subtle_hover)
                                    .children(color.map(|color| {
                                        ui.category_mark(
                                            ui.swatch(ui.palette.category(color)),
                                            color,
                                        )
                                    }))
                                    .child(name),
                            )
                            .child(div().flex_1().tabular_figures().child(format!(
                                "{} → {}",
                                shell_formatter.detail_duration(ms_to_duration(before)),
                                shell_formatter.detail_duration(ms_to_duration(after))
                            )))
                            .child(div().text_color(ui.palette.text_secondary).child(delta)),
                    )
                })),
        )
    }

    pub(in crate::app::shell::pages::rules) fn render_preview_rules(
        &self,
        view: &RuleEditorView<'_>,
        ui: &Widgets<'_>,
        rules: &[RulePreviewStatistics],
        cx: &gpui_kit::App,
    ) -> Div {
        let shell_formatter = view.context.env.read(cx).formatter;

        let space = &ui.metrics.space;
        let palette = ui.palette;
        let mut block = div().flex().flex_col().gap(space.xs).child(
            div()
                .ramp(ui, Ramp::Caption)
                .text_color(palette.text_secondary)
                .child(shell_formatter.text(Msg::RulesPreviewRulesHeading)),
        );
        if rules.is_empty() {
            return block.child(
                div()
                    .ramp(ui, Ramp::Caption)
                    .text_color(palette.text_tertiary)
                    .child(shell_formatter.text(Msg::RulesPreviewRulesEmpty)),
            );
        }
        block = block.children(rules.iter().enumerate().map(|(index, stat)| {
            let stats_line = shell_formatter.text_with(
                Msg::RulesPreviewHitCount,
                &[Arg::Count.with(&stat.matched_count.to_string())],
            );
            let rule_name = match view.rules.detail_state() {
                crate::model::LoadState::Ready(detail) => Some(detail),
                _ => None,
            }
            .and_then(|detail| {
                detail.entries.iter().find(|entry| {
                    entry
                        .qualified_target(view.rules.selected_key().unwrap_or(""))
                        .as_deref()
                        == Some(stat.rule.as_str())
                })
            })
            .map(|entry| shell_formatter.rule_entry_label(&entry.label))
            .unwrap_or_else(|| stat.rule.clone());
            div()
                .id(("rule-preview-stat", index))
                .flex()
                .flex_row()
                .flex_wrap()
                .items_center()
                .justify_between()
                .gap(space.s)
                .px(space.s)
                .py(space.xs)
                .rounded(ui.metrics.radius.control)
                .child(
                    div()
                        .ramp(ui, Ramp::Body)
                        .text_color(palette.text_primary)
                        .child(rule_name),
                )
                .child(
                    div()
                        .ramp(ui, Ramp::Caption)
                        .tabular_figures()
                        .text_color(palette.text_secondary)
                        .child(stats_line),
                )
        }));
        block
    }

    pub(in crate::app::shell::pages::rules) fn render_preview_samples(
        &self,
        view: &RuleEditorView<'_>,
        ui: &Widgets<'_>,
        samples: &[RulePreviewSample],
        truncated: bool,
        cx: &gpui_kit::App,
    ) -> Div {
        let shell_formatter = view.context.env.read(cx).formatter;

        let space = &ui.metrics.space;
        let palette = ui.palette;
        let visible_count = samples.len().min(PREVIEW_MAX_SAMPLES);
        let mut block = div().flex().flex_col().gap(space.xs).child(
            div()
                .ramp(ui, Ramp::Caption)
                .text_color(palette.text_secondary)
                .child(shell_formatter.text_with(
                    Msg::RulesPreviewSamplesHeading,
                    &[Arg::Count.with(&visible_count.to_string())],
                )),
        );
        if truncated {
            block = block.child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(space.xs)
                    .px(space.s)
                    .py(space.xs)
                    .rounded(ui.metrics.radius.control)
                    .bg(palette.fill_subtle_hover)
                    .ramp(ui, Ramp::Caption)
                    .text_color(palette.text_secondary)
                    .child(ui.icon(
                        IconName::TriangleAlert,
                        Density::Compact,
                        palette.status_caution,
                    ))
                    .child(shell_formatter.text_with(
                        Msg::RulesPreviewSamplesTruncated,
                        &[Arg::Count.with(&visible_count.to_string())],
                    )),
            );
        }
        if visible_count == 0 {
            return block.child(
                div()
                    .ramp(ui, Ramp::Caption)
                    .text_color(palette.text_tertiary)
                    .child(shell_formatter.text(Msg::RulesPreviewSamplesEmpty)),
            );
        }
        block.child(
            div()
                .id("rule-preview-samples-scroll")
                .flex()
                .flex_col()
                .gap(space.xs)
                .max_h(px(PREVIEW_SAMPLES_MAX_HEIGHT))
                .overflow_y_scroll()
                .children(samples.iter().take(PREVIEW_MAX_SAMPLES).enumerate().map(
                    |(index, sample)| self.render_preview_sample_row(view, ui, index, sample, cx),
                )),
        )
    }

    pub(in crate::app::shell::pages::rules) fn render_preview_sample_row(
        &self,
        view: &RuleEditorView<'_>,
        ui: &Widgets<'_>,
        index: usize,
        sample: &RulePreviewSample,
        cx: &gpui_kit::App,
    ) -> impl IntoElement {
        let shell_formatter = view.context.env.read(cx).formatter;

        let space = &ui.metrics.space;
        let palette = ui.palette;
        let duration = shell_formatter.detail_duration(ms_to_duration(
            sample.end_utc_ms.saturating_sub(sample.start_utc_ms),
        ));
        let change = format!(
            "{} → {}",
            shell_formatter.preview_output(&sample.before),
            shell_formatter.preview_output(&sample.after),
        );
        div()
            .id(("rule-preview-sample", index))
            .flex()
            .flex_col()
            .gap(space.xxs)
            .px(space.s)
            .py(space.xs)
            .rounded(ui.metrics.radius.control)
            .bg(palette.fill_card)
            .border_1()
            .border_color(palette.stroke_card)
            .child(
                div()
                    .flex()
                    .flex_row()
                    .flex_wrap()
                    .items_center()
                    .justify_between()
                    .gap(space.xs)
                    .child(
                        div()
                            .ramp(ui, Ramp::Caption)
                            .font(ui.mono_font())
                            .text_color(palette.text_primary)
                            .child(sample.rule.clone()),
                    )
                    .child(
                        div()
                            .ramp(ui, Ramp::Caption)
                            .tabular_figures()
                            .text_color(palette.text_tertiary)
                            .child(duration),
                    ),
            )
            .child(
                div()
                    .ramp(ui, Ramp::Caption)
                    .text_color(palette.text_secondary)
                    .whitespace_normal()
                    .child(
                        shell_formatter
                            .text_with(Msg::RulesPreviewSampleChange, &[Arg::Value.with(&change)]),
                    ),
            )
    }
}
