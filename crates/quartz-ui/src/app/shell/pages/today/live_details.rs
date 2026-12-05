//! Live sidebar selection, cancellation and rendering.
use crate::format::categories::CategoryFormat;
use crate::format::today::TodayFormat;
use crate::{
    app::{
        metrics::{Density, Ramp},
        shell::{OpenDetails, PanelContent, pages::today::TodayScreen},
        widgets::{ButtonContent, RampExt as _, SkeletonTone, Widgets},
    },
    format::Msg,
    layout::PanelPlacement,
    model::{
        CategoryColor, DetailsSubject, LoadProgress, QueryProgress,
        live_details::{CategoryDisplay, LiveDetails},
    },
    request::{DetailData, DetailGeneration, DetailRequest, DetailTarget, LoadDataError},
};
use gpui_kit::{
    Context, Div, InteractiveElement as _, IntoElement as _, ParentElement as _, Stateful,
    StatefulInteractiveElement as _, Styled as _, assets::IconName, div, px,
};

pub(in crate::app::shell) use crate::model::live_details::DetailPhase;
pub(in crate::app::shell) use crate::model::live_details::DetailUpdate;

const TITLE_BAR_HEIGHT: f32 = 4.;
const WEEK_HEIGHT: f32 = 88.;
const SKELETON_ROWS: usize = 6;
const SKELETON_ROW_HEIGHT: f32 = 28.;
#[derive(Clone, PartialEq, Eq)]
pub(in crate::app::shell) enum PanelHeading {
    Intervals,
    Text(String),
    HiddenDocument,
}
impl std::fmt::Debug for PanelHeading {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Intervals => formatter.write_str("Intervals"),
            Self::Text(_) => formatter.write_str("Text([redacted])"),
            Self::HiddenDocument => formatter.write_str("HiddenDocument"),
        }
    }
}
pub(in crate::app::shell) struct LivePanel {
    pub request: DetailRequest,
    pub heading: PanelHeading,
    pub subtitle: Option<String>,
    pub color: Option<CategoryColor>,
    pub phase: DetailPhase,
}
impl std::fmt::Debug for LivePanel {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("LivePanel")
            .field("request", &self.request)
            .field("heading", &self.heading)
            .field("has_subtitle", &self.subtitle.is_some())
            .field("color", &self.color)
            .field("phase", &self.phase)
            .finish()
    }
}
impl LivePanel {
    pub(in crate::app::shell) fn apply_progress(
        &mut self,
        active_generation: DetailGeneration,
        incoming_generation: DetailGeneration,
        progress: QueryProgress,
    ) -> DetailUpdate {
        self.phase
            .apply_progress(active_generation, incoming_generation, progress)
    }

    pub(in crate::app::shell) fn apply_loaded(
        &mut self,
        active_generation: DetailGeneration,
        incoming_generation: DetailGeneration,
        result: Result<DetailData, LoadDataError>,
    ) -> DetailUpdate {
        self.phase.apply_loaded(
            &self.request,
            active_generation,
            incoming_generation,
            result,
        )
    }
}
impl TodayScreen {
    pub(in crate::app::shell) fn cancel_details(&mut self, cx: &mut Context<Self>) {
        let shell_panel = self.context.nav.read(cx).panel;

        if shell_panel == Some(crate::app::shell::side_panel::SidePanel::Details) {
            cx.emit(crate::app::shell::pages::today::host::TodayEvent::Panel(
                None,
            ));
        }
        if self.state.panels.details.take().is_some() {
            self.send_detail_intent(None, cx);
        }
    }

    pub(in crate::app::shell) fn select_live_details(
        &mut self,
        subject: DetailsSubject,
        cx: &mut Context<Self>,
    ) {
        if let Some(request) = self
            .state
            .panels
            .open_live_details(&self.state.day, subject)
        {
            self.send_detail_intent(Some(request), cx);
        }
    }
    pub(in crate::app::shell) fn send_detail_intent(
        &mut self,
        request: Option<DetailRequest>,
        cx: &mut Context<Self>,
    ) {
        self.state.panels.detail_generation = self.state.panels.detail_generation.next();
        let generation = self.state.panels.detail_generation;
        let Some(live) = &self.data.live else {
            return;
        };
        let Some(link) = live.link.clone() else {
            return;
        };
        cx.spawn(async move |this, cx| {
            if let Err(source) = link.select_details(request, generation).await {
                let _ = this.update(cx, |this, cx| {
                    this.detail_loaded(generation, Err(source.into()), cx)
                });
            }
        })
        .detach();
    }
    pub(crate) fn detail_loading(&mut self, generation: DetailGeneration, cx: &mut Context<Self>) {
        if self.state.panels.apply_detail_loading(generation) {
            cx.notify();
        }
    }
    pub(crate) fn detail_progress(
        &mut self,
        generation: DetailGeneration,
        progress: QueryProgress,
        cx: &mut Context<Self>,
    ) {
        if self
            .state
            .panels
            .apply_detail_progress(generation, progress)
        {
            cx.notify();
        }
    }
    pub(crate) fn detail_loaded(
        &mut self,
        generation: DetailGeneration,
        result: Result<DetailData, LoadDataError>,
        cx: &mut Context<Self>,
    ) {
        if self.state.panels.apply_detail_loaded(generation, result) {
            cx.notify();
        }
    }
    pub(super) fn retry_details(&mut self, cx: &mut Context<Self>) {
        let Some(OpenDetails {
            content: PanelContent::Live(panel),
            ..
        }) = &mut self.state.panels.details
        else {
            return;
        };
        panel.phase = DetailPhase::Loading(LoadProgress::Waiting);
        let request = panel.request.clone();
        self.send_detail_intent(Some(request), cx);
        cx.notify();
    }
    pub(in crate::app::shell) fn render_live_details(
        &self,
        ui: &Widgets<'_>,
        measure: &crate::app::measure::TextMeasure<'_>,
        panel: &LivePanel,
        placement: PanelPlacement,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let shell_formatter = self.context.env.read(cx).formatter;

        let body = match &panel.phase {
            DetailPhase::Loading(progress) => {
                crate::app::shell::progress::query_progress_view(ui, shell_formatter, *progress)
                    .unwrap_or_else(|| {
                        div().flex().flex_col().gap(ui.metrics.space.m).children(
                            (0..SKELETON_ROWS).map(|_| {
                                ui.skeleton_block(SkeletonTone::Subtle)
                                    .h(px(SKELETON_ROW_HEIGHT))
                                    .w_full()
                                    .rounded(ui.metrics.radius.control)
                            }),
                        )
                    })
            }
            DetailPhase::Failed(error) => div()
                .flex()
                .flex_col()
                .min_w(px(0.))
                .gap(ui.metrics.space.s)
                .child(
                    div()
                        .ramp(ui, Ramp::BodyStrong)
                        .child(shell_formatter.text(Msg::DetailsFailed)),
                )
                .child(
                    div()
                        .ramp(ui, Ramp::Body)
                        .text_color(ui.palette.text_secondary)
                        .child(shell_formatter.text(if error.is_busy() {
                            Msg::DayBusy
                        } else {
                            Msg::DetailsFailedMessage
                        })),
                )
                .child(
                    div()
                        .ramp(ui, Ramp::Caption)
                        .font(ui.mono_font())
                        .child(error.code().to_string()),
                )
                .child(
                    ui.button(
                        "retry-details",
                        Density::Compact,
                        ButtonContent::Label(shell_formatter.text(Msg::RetryDay)),
                    )
                    .on_click(cx.listener(|this, _, _, cx| this.retry_details(cx))),
                ),
            DetailPhase::Ready(data) => self.live_detail_body(ui, measure, panel, data, cx),
        };
        let header_icon = match &panel.request.target {
            DetailTarget::Document { .. } => IconName::FileText,
            DetailTarget::App(_) => IconName::SquareTerminal,
            DetailTarget::Segment { .. } => match &panel.heading {
                PanelHeading::Intervals => IconName::Clock,
                PanelHeading::Text(_) | PanelHeading::HiddenDocument => IconName::SquareTerminal,
            },
        };
        let header_text = match &panel.heading {
            PanelHeading::Intervals => shell_formatter.text(Msg::DetailsIntervals),
            PanelHeading::Text(text) => text.clone(),
            PanelHeading::HiddenDocument => shell_formatter.text(Msg::RankingHiddenDocument),
        };
        let header = ui.panel_head(
            crate::app::widgets::HeaderOptions {
                title: &header_text,
                description: panel.subtitle.as_deref(),
                meta: None,
            },
            None,
            Some(
                self.application_icon(
                    ui,
                    panel.request.app(),
                    header_icon,
                    Density::Standard,
                    ui.palette.text_primary,
                    cx,
                )
                .into_any_element(),
            ),
            None,
            ui.icon_button(
                "details-close",
                Density::Standard,
                IconName::Close,
                shell_formatter.text(Msg::SelfregClose),
                crate::app::widgets::ControlState::Rest,
            )
            .on_click(cx.listener(|this, _, window, cx| this.close_side_panel(window, cx))),
        );
        let content = ui
            .panel_content("details-scroll")
            .track_scroll(&self.state.panels.details_scroll)
            .child(body);
        ui.panel(
            "details-panel",
            placement,
            div()
                .child(header)
                .children(self.render_today_panel_tabs(ui, cx)),
            content,
            Some(self.details_actions(ui, cx).into_any_element()),
        )
        .track_focus(&self.panel_focus)
        .on_key_down(
            cx.listener(|this, event, window, cx| {
                this.dismiss_overlay_on_escape(event, window, cx)
            }),
        )
    }
    pub(super) fn title_duration(ui: &Widgets<'_>, duration: String, width: f32) -> Div {
        div()
            .w(px(width))
            .flex_shrink_0()
            .flex()
            .justify_end()
            .ramp(ui, Ramp::Caption)
            .tabular_figures()
            .text_color(ui.palette.text_secondary)
            .child(
                div()
                    .min_w(px(0.))
                    .overflow_hidden()
                    .whitespace_nowrap()
                    .text_ellipsis()
                    .child(duration),
            )
    }
    pub(super) fn detail_mark(ui: &Widgets<'_>, body: Div, category: Option<CategoryColor>) -> Div {
        match category {
            Some(category) => ui.category_mark(body, category),
            None => body.bg(ui.palette.accent_fill),
        }
    }
    pub(super) fn detail_category(
        &self,
        ui: &Widgets<'_>,
        category: &CategoryDisplay,
        cx: &gpui_kit::App,
    ) -> Div {
        let shell_formatter = self.context.env.read(cx).formatter;

        div()
            .flex()
            .min_w(px(0.))
            .max_w_full()
            .items_center()
            .gap(ui.metrics.space.xs)
            .ramp(ui, Ramp::Caption)
            .child(ui.category_mark(
                ui.swatch(ui.palette.category(category.color)),
                category.color,
            ))
            .child(
                div()
                    .min_w(px(0.))
                    .whitespace_normal()
                    .child(shell_formatter.category_name(&category.name)),
            )
    }
    pub(super) fn live_detail_body(
        &self,
        ui: &Widgets<'_>,
        measure: &crate::app::measure::TextMeasure<'_>,
        panel: &LivePanel,
        data: &LiveDetails,
        cx: &gpui_kit::App,
    ) -> Div {
        let shell_formatter = self.context.env.read(cx).formatter;

        let mut body = div().flex().flex_col().gap(ui.metrics.space.l);
        if matches!(panel.request.target, DetailTarget::Segment { .. }) {
            let rows = div().flex().flex_col().gap(ui.metrics.space.s).children(
                data.intervals.iter().map(|interval| {
                    ui.card()
                        .p(ui.metrics.space.m)
                        .flex()
                        .flex_col()
                        .min_w(px(0.))
                        .gap(ui.metrics.space.xs)
                        .child(
                            div()
                                .flex()
                                .flex_wrap()
                                .min_w(px(0.))
                                .gap(ui.metrics.space.s)
                                .justify_between()
                                .ramp(ui, Ramp::BodyStrong)
                                .child(format!(
                                    "{} – {}",
                                    self.clock_utc(interval.range.start, cx),
                                    self.clock_utc(interval.range.end, cx)
                                ))
                                .child(shell_formatter.detail_duration(interval.duration)),
                        )
                        .children(interval.app.as_ref().map(|app| {
                            div()
                                .min_w(px(0.))
                                .w_full()
                                .whitespace_normal()
                                .ramp(ui, Ramp::Caption)
                                .child(app.clone())
                        }))
                        .children(interval.domain.as_ref().map(|domain| {
                            div()
                                .flex()
                                .items_center()
                                .min_w(px(0.))
                                .gap(ui.metrics.space.s)
                                .ramp(ui, Ramp::Caption)
                                .text_color(ui.palette.text_secondary)
                                .child(ui.icon(
                                    IconName::Globe,
                                    Density::Compact,
                                    ui.palette.text_secondary,
                                ))
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w(px(0.))
                                        .whitespace_normal()
                                        .child(shell_formatter.rank_label(domain)),
                                )
                        }))
                        .children(interval.title.as_ref().map(|title| {
                            div()
                                .min_w(px(0.))
                                .w_full()
                                .whitespace_normal()
                                .ramp(ui, Ramp::Caption)
                                .child(title.clone())
                        }))
                        .child(self.detail_category(ui, &interval.category, cx))
                        .child(
                            div()
                                .ramp(ui, Ramp::Caption)
                                .text_color(ui.palette.text_secondary)
                                .min_w(px(0.))
                                .w_full()
                                .whitespace_normal()
                                .child(shell_formatter.detail_source(&interval.source)),
                        )
                }),
            );
            body = body.child(self.section(
                ui,
                Msg::DetailsIntervals,
                if data.intervals.is_empty() {
                    div()
                        .ramp(ui, Ramp::Body)
                        .text_color(ui.palette.text_secondary)
                        .child(shell_formatter.text(Msg::DetailsEmpty))
                } else {
                    rows
                },
                cx,
            ));
        }
        if let Some(entity) = &data.entity {
            let longest = entity
                .daily
                .iter()
                .map(|day| day.duration)
                .max()
                .unwrap_or_default();
            let bars =
                div()
                    .flex()
                    .gap(ui.metrics.space.s)
                    .h(px(WEEK_HEIGHT))
                    .items_end()
                    .children(entity.daily.iter().map(|day| {
                        div().flex_1().h(px(WEEK_HEIGHT)).flex().items_end().child(
                            Self::detail_mark(
                                ui,
                                div()
                                    .w_full()
                                    .h(px(WEEK_HEIGHT
                                        * crate::model::Share::of(day.duration, longest)
                                            .fraction()))
                                    .rounded_t(ui.metrics.timeline.block_radius),
                                panel.color,
                            ),
                        )
                    }));
            let labels = div()
                .flex()
                .px(ui.metrics.space.s)
                .children(entity.daily.iter().map(|day| {
                    let label = if self
                        .data
                        .live
                        .as_ref()
                        .is_some_and(|live| day.date == live.snapshot.logical_date)
                    {
                        shell_formatter.text(Msg::DetailsToday)
                    } else {
                        shell_formatter.weekday(day.date.weekday())
                    };
                    div()
                        .flex_1()
                        .min_w(px(0.))
                        .overflow_hidden()
                        .px(ui.metrics.space.xxs)
                        .child(ui.axis_label(label, ui.palette.text_secondary))
                }));
            body = body.child(
                self.section(
                    ui,
                    Msg::DetailsWeek,
                    div()
                        .child(ui.plot_area().p(ui.metrics.space.s).child(bars))
                        .child(labels),
                    cx,
                ),
            );
            let title_max = entity
                .titles
                .iter()
                .map(|row| row.duration)
                .max()
                .unwrap_or_default();
            let durations: Vec<_> = entity
                .titles
                .iter()
                .map(|row| shell_formatter.duration(row.duration))
                .collect();
            let value_width = crate::app::shell::pages::today::details::TITLE_VALUE_RANGE
                .select(measure.widths(durations.iter().map(String::as_str), Ramp::Caption));
            let titles = div().flex().flex_col().gap(ui.metrics.space.xs).children(
                entity.titles.iter().zip(durations).map(|(row, duration)| {
                    div()
                        .flex()
                        .items_center()
                        .gap(ui.metrics.space.m)
                        .min_h(ui.height_for_text(
                            ui.metrics.density(Density::Compact).row_height,
                            Ramp::Caption,
                        ))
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
                                .min_w(px(crate::app::widgets::PROPORTION_BAR_MIN_WIDTH))
                                .h(
                                    if ui.palette.contrast == crate::app::tokens::ContrastMode::High
                                    {
                                        ui.metrics.space.s
                                    } else {
                                        px(TITLE_BAR_HEIGHT)
                                    },
                                )
                                .rounded(ui.metrics.timeline.block_radius)
                                .bg(ui.palette.fill_subtle_hover)
                                .child(Self::detail_mark(
                                    ui,
                                    div()
                                        .h_full()
                                        .w(gpui_kit::relative(
                                            crate::model::Share::of(row.duration, title_max)
                                                .fraction(),
                                        ))
                                        .rounded(ui.metrics.timeline.block_radius),
                                    panel.color,
                                )),
                        )
                        .child(Self::title_duration(ui, duration, value_width))
                }),
            );
            body = body.child(self.section(
                ui,
                Msg::DetailsTitles,
                if entity.titles.is_empty() {
                    div()
                        .ramp(ui, Ramp::Caption)
                        .text_color(ui.palette.text_secondary)
                        .child(shell_formatter.text(Msg::DetailsNoTitles))
                } else {
                    titles
                },
                cx,
            ));
            let rules = div()
                .flex()
                .flex_col()
                .min_w(px(0.))
                .gap(ui.metrics.space.s)
                .children(entity.rules.iter().map(|rule| {
                    div()
                        .flex()
                        .flex_col()
                        .min_w(px(0.))
                        .gap(ui.metrics.space.xs)
                        .child(
                            div()
                                .ramp(ui, Ramp::Caption)
                                .min_w(px(0.))
                                .w_full()
                                .whitespace_normal()
                                .child(shell_formatter.rule_label(&rule.label)),
                        )
                        .child(
                            div()
                                .ramp(ui, Ramp::Caption)
                                .font(ui.mono_font())
                                .text_color(ui.palette.text_secondary)
                                .min_w(px(0.))
                                .w_full()
                                .whitespace_normal()
                                .child(rule.identity.as_str().to_owned()),
                        )
                        .child(self.detail_category(ui, &rule.category, cx))
                }));
            body = body.child(self.section(
                ui,
                Msg::DetailsRules,
                if entity.rules.is_empty() {
                    div()
                        .ramp(ui, Ramp::Caption)
                        .text_color(ui.palette.text_secondary)
                        .child(shell_formatter.text(Msg::DetailsNoRule))
                } else {
                    rules
                },
                cx,
            ));
        }
        body
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        app::{
            runtime::ThemeBundle,
            tokens::{Palette, SystemColors},
        },
        model::PaletteSlot,
        text_scale::TextScale,
    };
    #[test]
    pub(super) fn detail_category_marks_use_patterns_and_title_durations_use_tabular_figures() {
        let theme = ThemeBundle::embedded().expect("theme");
        let colors: SystemColors = serde_json::from_str(include_str!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/themes/preview-high-contrast.json"
        )))
        .expect("colors");
        let palette = Palette::high_contrast(&colors);
        let ui = Widgets {
            palette: &palette,
            metrics: theme.tokens.metrics(),
            text_scale: TextScale::UNSCALED,
        };
        for slot in PaletteSlot::ALL {
            let mut mark = TodayScreen::detail_mark(&ui, div(), Some(CategoryColor::Palette(slot)));
            assert_eq!(
                mark.style().background,
                Some(colors.window.into()),
                "category marks must use the opaque patterned surface"
            );
            let mut swatch = ui.category_mark(
                ui.swatch(palette.category(CategoryColor::Palette(slot))),
                CategoryColor::Palette(slot),
            );
            assert_eq!(swatch.style().background, Some(colors.window.into()));
        }
        let mut duration = TodayScreen::title_duration(&ui, "1h 5m".into(), 60.);
        assert_eq!(
            duration.style().text_style().font_features,
            Some(Widgets::tabular_figures())
        );
    }

    #[test]
    pub(super) fn late_detail_response_for_previous_subject_is_ignored() {
        use crate::request::{EntityData, EntityKey};
        use quartz_schema as wire;
        use quartz_schema::query::{DocumentRef, ReferenceRange};

        let date: wire::topic::LocalDate = "2026-11-21".parse().expect("date");
        let reference_range = ReferenceRange {
            start_utc_ms: 0,
            end_utc_ms: 86_400_000,
        };
        let doc_prev = DocumentRef::from_encoded("doc:prev".into());
        let doc_curr = DocumentRef::from_encoded("doc:curr".into());
        let prev_request = DetailRequest {
            date,
            target: DetailTarget::Document {
                document_ref: doc_prev.clone(),
                reference_range,
            },
        };
        let curr_request = DetailRequest {
            date,
            target: DetailTarget::Document {
                document_ref: doc_curr.clone(),
                reference_range,
            },
        };
        let daily: Vec<wire::query::EntityDailyDuration> = (0..wire::query::ENTITY_DETAIL_DAYS)
            .map(|index| wire::query::EntityDailyDuration {
                local_date: date
                    .checked_sub(
                        jiff::Span::new().days(
                            i64::try_from(wire::query::ENTITY_DETAIL_DAYS - index - 1)
                                .expect("seven days"),
                        ),
                    )
                    .expect("daily date"),
                active_ms: 1_000,
            })
            .collect();

        let previous_gen = DetailGeneration::default().next();
        let current_gen = previous_gen.next();
        let mut panel = LivePanel {
            request: curr_request.clone(),
            heading: PanelHeading::Text("curr.rs".into()),
            subtitle: None,
            color: None,
            phase: DetailPhase::Loading(LoadProgress::Waiting),
        };

        let late_previous = DetailData {
            request: prev_request,
            intervals: Vec::new(),
            entities: vec![EntityData {
                entity: EntityKey::Document(doc_prev),
                daily: daily.clone(),
                titles: Vec::new(),
                rules: Vec::new(),
            }],
        };
        assert_eq!(
            panel.apply_loaded(current_gen, previous_gen, Ok(late_previous)),
            DetailUpdate::Ignored
        );
        assert!(matches!(panel.phase, DetailPhase::Loading(_)));

        let current_response = DetailData {
            request: curr_request,
            intervals: Vec::new(),
            entities: vec![EntityData {
                entity: EntityKey::Document(doc_curr),
                daily,
                titles: Vec::new(),
                rules: Vec::new(),
            }],
        };
        assert_eq!(
            panel.apply_loaded(current_gen, current_gen, Ok(current_response)),
            DetailUpdate::Applied
        );
        assert!(matches!(panel.phase, DetailPhase::Ready(_)));
    }
}
