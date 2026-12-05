use super::TodayScreen;
use crate::{
    app::{
        metrics::{Density, Ramp},
        shell::pages::categories::CategoryStore,
        widgets::{ButtonContent, MenuItem, RampExt as _, Widgets},
    },
    format::{Arg, Formatter, Msg, categories::CategoryFormat as _},
    model::{
        ClassificationRulePrefill, Day, LoadState, MainBlock, MutationActivity, SegmentId,
        TimeSpan, unclassified::prefill_for_segment,
    },
    request::UtcRange,
};
use gpui_kit::{
    AnyElement, Context, Entity, InteractiveElement as _, IntoElement as _, KeyDownEvent,
    ParentElement as _, Pixels, Point, StatefulInteractiveElement as _, Styled as _, Window,
    anchored, assets::IconName, div, point, prelude::FluentBuilder as _, px,
};

/// Fallback horizontal anchor when opening the classify menu via keyboard before plot layout.
const KEYBOARD_MENU_FALLBACK_X: f32 = 160.;
/// Horizontal inset from the plot left edge when opening the classify menu via keyboard `C`.
const KEYBOARD_MENU_OFFSET_X: f32 = 24.;
/// Vertical anchor when opening the classify menu via keyboard `C`.
const KEYBOARD_MENU_OFFSET_Y: f32 = 220.;

impl TodayScreen {
    pub(in crate::app::shell) fn handle_page_key(
        &mut self,
        event: &KeyDownEvent,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.state.calendar.is_open()
            || self.state.panels.annotations.draft().is_some()
            || !matches!(
                self.state.day.source(),
                crate::app::shell::DaySource::Live(_)
            )
        {
            return false;
        }
        let mods = &event.keystroke.modifiers;
        if mods.control || mods.alt || mods.platform || mods.function {
            return false;
        }
        if !event.keystroke.key.eq_ignore_ascii_case("c") {
            return false;
        }
        let Some(range) = self.state.panels.selected_segment_utc_range() else {
            return false;
        };
        let anchor_x = self
            .state
            .timeline
            .plot_origin_x()
            .unwrap_or(KEYBOARD_MENU_FALLBACK_X)
            + KEYBOARD_MENU_OFFSET_X;
        let rule = self.state.panels.selected_rule_prefill(&self.state.day);
        self.open_classify_menu(
            range,
            point(px(anchor_x), px(KEYBOARD_MENU_OFFSET_Y)),
            rule,
            cx,
        );
        true
    }

    pub(super) fn open_segment_classify_menu(
        &mut self,
        id: SegmentId,
        position: Point<Pixels>,
        cx: &mut Context<Self>,
    ) {
        let Some(segment) = self.state.day.segment(id) else {
            return;
        };
        let Some(range) = self.state.day.utc_range(segment.span) else {
            return;
        };
        let rule = prefill_for_segment(segment.domain.as_deref(), self.state.day.app(segment.app));
        self.open_classify_menu(range, position, rule, cx);
    }

    pub(super) fn open_span_classify_menu(
        &mut self,
        span: TimeSpan,
        position: Point<Pixels>,
        cx: &mut Context<Self>,
    ) {
        let Some(range) = self.state.day.utc_range(span) else {
            return;
        };
        self.open_classify_menu(range, position, None, cx);
    }

    pub(super) fn open_classify_menu(
        &mut self,
        range: UtcRange,
        position: Point<Pixels>,
        rule: Option<ClassificationRulePrefill>,
        cx: &mut Context<Self>,
    ) {
        if !matches!(
            self.state.day.source(),
            crate::app::shell::DaySource::Live(_)
        ) {
            return;
        }
        if self.state.panels.annotations.day_context().is_none() {
            let context = self.state.day.live_time_context();
            let _ = self
                .state
                .panels
                .annotations
                .set_day_context(context, crate::model::PageVisibility::Hidden);
        }
        self.ensure_categories_loaded_for_annotations(cx);
        self.state.calendar.dismiss();
        self.state
            .timeline
            .open_classify_menu(range, position, rule);
        cx.notify();
    }

    pub(super) fn create_classification_rule(
        &mut self,
        prefill: ClassificationRulePrefill,
        cx: &mut Context<Self>,
    ) {
        self.set_page(crate::app::shell::Page::Rules, cx);
        self.open_prefilled_classification_rule_set(prefill, cx);
    }
}

/// Narrowest the segment "Classify as…" context menu gets.
const CONTEXT_MENU_MIN_WIDTH: f32 = 220.;
/// Widest the segment "Classify as…" context menu gets.
const CONTEXT_MENU_MAX_WIDTH: f32 = 220.;
/// Maximum scrollable height for the active categories list inside the context menu.
const CONTEXT_MENU_MAX_HEIGHT: f32 = 320.;

/// Anchored "Classify as…" context menu state for a timeline segment or active block (H15).
#[derive(Clone, PartialEq)]
pub(in crate::app::shell) struct SegmentContextMenu {
    pub(super) range: UtcRange,
    pub(super) position: Point<Pixels>,
    /// Prefill for the "Create rule for …" item: the segment's website domain or else its app.
    pub(super) rule: Option<ClassificationRulePrefill>,
}
impl std::fmt::Debug for SegmentContextMenu {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("SegmentContextMenu")
            .field("range", &self.range)
            .field("position", &self.position)
            .field("rule", &"[redacted]")
            .finish()
    }
}

impl SegmentContextMenu {
    pub(in crate::app::shell) fn new(
        range: UtcRange,
        position: Point<Pixels>,
        rule: Option<ClassificationRulePrefill>,
    ) -> Self {
        Self {
            range,
            position,
            rule,
        }
    }
}

pub(super) struct CategoryMenuView<'a> {
    pub(super) formatter: Formatter,
    pub(super) day: &'a Day,
    pub(super) categories: &'a Entity<CategoryStore>,
    pub(super) activity: MutationActivity,
}

impl SegmentContextMenu {
    pub(super) fn render(
        &self,
        view: &CategoryMenuView<'_>,
        ui: &Widgets<'_>,
        cx: &Context<TodayScreen>,
    ) -> AnyElement {
        let shell_formatter = view.formatter;

        let menu = self;
        let palette = ui.palette;
        let space = &ui.metrics.space;
        let busy = view.activity == MutationActivity::Busy;
        let range = menu.range;
        let current_category = view.day.span_for_utc(range).and_then(|span| {
            view.day.main_track().iter().find_map(|block| match block {
                MainBlock::Active {
                    span: block_span,
                    category,
                } if block_span.start() <= span.start() && block_span.end() > span.start() => {
                    Some(&view.day.category(*category).name)
                }
                _ => None,
            })
        });

        let category_rows = match view.categories.read(cx).model().categories_state() {
            LoadState::Loading => div()
                .px(space.s)
                .py(space.xs)
                .ramp(ui, Ramp::Caption)
                .text_color(palette.text_secondary)
                .child(shell_formatter.text(Msg::TodayAnnotationsEditorCategoryLoading))
                .into_any_element(),
            LoadState::Stale | LoadState::Failed(_) => div()
                .px(space.s)
                .py(space.xs)
                .flex()
                .flex_col()
                .gap(space.xs)
                .child(
                    div()
                        .ramp(ui, Ramp::Caption)
                        .text_color(palette.text_secondary)
                        .whitespace_normal()
                        .child(shell_formatter.text(Msg::RulesCategoriesLoadFailedTitle)),
                )
                .child(
                    div().child(
                        ui.button(
                            "segment-classify-reload-cats",
                            Density::Compact,
                            ButtonContent::Label(shell_formatter.text(Msg::RetryDay)),
                        )
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.reload_rules_categories(cx);
                            cx.notify();
                        })),
                    ),
                )
                .into_any_element(),
            LoadState::Ready(catalog) => {
                let active = catalog.active_items();
                if active.is_empty() {
                    div()
                        .px(space.s)
                        .py(space.xs)
                        .ramp(ui, Ramp::Caption)
                        .text_color(palette.text_secondary)
                        .child(shell_formatter.text(Msg::RulesCategoriesEmpty))
                        .into_any_element()
                } else {
                    div()
                        .id("segment-classify-categories")
                        .flex()
                        .flex_col()
                        .gap(space.xxs)
                        .max_h(px(CONTEXT_MENU_MAX_HEIGHT))
                        .overflow_y_scroll()
                        .children(active.into_iter().enumerate().map(|(index, item)| {
                            let target_uuid = item.uuid.clone();
                            div()
                                .id(("segment-classify-cat", index))
                                .flex()
                                .items_center()
                                .gap(space.s)
                                .min_h(ui.metrics.density(Density::Compact).row_height)
                                .px(space.s)
                                .rounded(ui.metrics.radius.control)
                                .ramp(ui, Ramp::Body)
                                .text_color(if busy {
                                    palette.text_disabled
                                } else {
                                    palette.text_primary
                                })
                                .when(!busy, |row| {
                                    row.cursor_pointer().hover(ui.subtle_hover()).on_click(
                                        cx.listener(move |this, _, _, cx| {
                                            this.state.timeline.dismiss_segment_menu();
                                            this.quick_classify_range(
                                                range,
                                                target_uuid.clone(),
                                                cx,
                                            );
                                        }),
                                    )
                                })
                                .child(div().w(space.l).flex_shrink_0().when(
                                    current_category == Some(&item.display_name),
                                    |check| {
                                        check.child(ui.icon(
                                            IconName::Check,
                                            Density::Compact,
                                            palette.text_primary,
                                        ))
                                    },
                                ))
                                .child(ui.category_mark(
                                    ui.swatch(palette.category(item.color)),
                                    item.color,
                                ))
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w(px(0.))
                                        .overflow_hidden()
                                        .whitespace_nowrap()
                                        .text_ellipsis()
                                        .child(shell_formatter.category_name(&item.display_name)),
                                )
                        }))
                        .into_any_element()
                }
            }
        };

        let other_row = div()
            .id("segment-classify-other")
            .flex()
            .items_center()
            .gap(space.s)
            .min_h(ui.metrics.density(Density::Compact).row_height)
            .px(space.s)
            .rounded(ui.metrics.radius.control)
            .ramp(ui, Ramp::Body)
            .text_color(if busy {
                palette.text_disabled
            } else {
                palette.text_primary
            })
            .when(!busy, |row| {
                row.cursor_pointer()
                    .hover(ui.subtle_hover())
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.state.timeline.dismiss_segment_menu();
                        this.open_create_annotation_range(range, None, window, cx);
                    }))
            })
            .child(shell_formatter.text(Msg::TimelineClassifyMenuOther));

        anchored()
            .position(menu.position)
            .snap_to_window_with_margin(space.s)
            .child(
                ui.flyout()
                    .id("segment-classify-menu")
                    .min_w(px(CONTEXT_MENU_MIN_WIDTH))
                    .max_w(px(CONTEXT_MENU_MAX_WIDTH))
                    .p(space.xs)
                    .rounded(ui.metrics.radius.overlay)
                    .shadow(ui.shadows(&ui.metrics.shadow.overlay))
                    .flex()
                    .flex_col()
                    .gap(space.xxs)
                    .text_color(palette.text_primary)
                    .occlude()
                    .on_any_mouse_down(|_, _, cx| cx.stop_propagation())
                    .on_mouse_down_out(cx.listener(|this, _: &gpui_kit::MouseDownEvent, _, cx| {
                        this.state.timeline.dismiss_segment_menu();
                        cx.notify();
                    }))
                    .child(ui.menu_header(&shell_formatter.text(Msg::TimelineClassifyMenuTitle)))
                    .child(category_rows)
                    .child(
                        div()
                            .h(ui.metrics.layout.divider)
                            .my(space.xxs)
                            .bg(palette.stroke_divider),
                    )
                    .child(other_row)
                    .children(menu.rule.as_ref().map(|prefill| {
                        let label = shell_formatter.text_with(
                            Msg::TimelineClassifyCreateRule,
                            &[Arg::Name.with(&prefill.rule_label)],
                        );
                        let prefill = prefill.clone();
                        ui.menu_item(
                            "segment-create-rule",
                            MenuItem {
                                label: &label,
                                ..Default::default()
                            },
                        )
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.state.timeline.dismiss_segment_menu();
                            this.create_classification_rule(prefill.clone(), cx);
                        }))
                    })),
            )
            .into_any_element()
    }
}
