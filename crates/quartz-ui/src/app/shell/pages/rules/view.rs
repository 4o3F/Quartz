//! Rule-set browsing, detail, enablement and confirmed deletion.
use crate::format::rules::RulesFormat;
mod detail;
mod menus;

use gpui_kit::{
    AnyElement, AppContext as _, Context, Div, InteractiveElement as _, IntoElement, KeyDownEvent,
    ParentElement as _, StatefulInteractiveElement as _, Styled as _, Window, anchored,
    assets::IconName, div, prelude::FluentBuilder as _, px,
};
use quartz_protocol::ErrorKind;
use quartz_schema::rules::{
    AuthoredRuleKind, RuleEntryKind, RuleEntryState, RuleSetSource, RuleView, RuleWarningCode,
};

use crate::{
    app::{
        metrics::{Density, Ramp},
        shell::pages::rules::{RulesScreen, host::RulesEvent},
        tokens::ContrastMode,
        widgets::{
            ButtonContent, ChipTone, ControlState, InfoBarOptions, InfoBarStyle, MenuItem,
            RampExt as _, SkeletonTone, Tab, Widgets,
        },
    },
    format::{Arg, Msg},
    layout::ChartArrangement,
    model::{
        DeleteConfirmation, FlatTreeRow, LeaveConfirmation, LeaveTarget, LoadState,
        MutationActivity, NodeEnablement, ResolvedCategory, RuleEntryDetail, RuleSetDetail,
        RuleSetEnablement, RuleTree, RuleTreeNode, RulesEffect, RulesKeyAction, RulesMutation,
        RulesTab, TreeDirection,
    },
    request::{LoadDataError, LoadDataErrorCode, RequestCoreError},
};

/// Master width from `docs/design/redesign/src/quartz/shell.tsx::MasterDetailPage`.
const TREE_PANE_WIDTH: f32 = 340.;
/// Horizontal indentation per tree depth level.
const TREE_INDENT_STEP: f32 = 20.;
/// Maximum tree depth applied to horizontal indentation so deep user trees stay readable.
pub(in crate::app::shell) const MAX_INDENT_DEPTH: usize = 6;
/// Minimum height of one tree row; expands with text scale.
const TREE_ROW_MIN_HEIGHT: f32 = 48.;
/// Static skeleton row count while loading the rule-set tree.
const SKELETON_TREE_ROWS: usize = 5;
/// Height of one static tree skeleton placeholder.
const SKELETON_TREE_HEIGHT: f32 = 40.;
/// Static skeleton row count while loading rule-set entries.
const SKELETON_DETAIL_ROWS: usize = 4;
/// Height of one static detail skeleton placeholder.
const SKELETON_DETAIL_HEIGHT: f32 = 52.;
/// Width of the inline loading chip when rule-entry category metadata is still loading.
const SKELETON_CHIP_WIDTH: f32 = 64.;
/// Height of the inline loading chip when rule-entry category metadata is still loading.
const SKELETON_CHIP_HEIGHT: f32 = 18.;
/// Compact pill badge horizontal padding.
const BADGE_PADDING_X: f32 = 6.;
/// Compact pill badge vertical padding.
const BADGE_PADDING_Y: f32 = 2.;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::app::shell) enum BadgeTone {
    Neutral,
    Accent,
    Caution,
    Critical,
}

#[derive(Debug, Clone)]
pub(in crate::app::shell) enum RulesMenu {
    RuleSet {
        key: String,
        position: gpui_kit::Point<gpui_kit::Pixels>,
    },
}

pub(in crate::app::shell) fn tree_indent(depth: usize) -> f32 {
    f32::from(u16::try_from(depth.min(MAX_INDENT_DEPTH)).unwrap_or(0)) * TREE_INDENT_STEP
}

#[derive(Debug, Clone, Copy)]
pub(super) struct RulesErrorText {
    pub title: Msg,
    pub message: Msg,
}

impl RulesScreen {
    pub(in crate::app::shell) fn open_rules_page(&mut self, cx: &mut Context<Self>) {
        cx.emit(RulesEvent::CategoryPanel(false));
        let effect = self.state.rules.open();
        self.run_rules_effect(effect, cx);
        self.categories.update(cx, |store, cx| store.open(cx));
        if self.state.rules.active_tab() == RulesTab::Unclassified {
            self.open_unclassified_tab(cx);
        }
    }

    /// Reloads the rule-set tree on explicit user request.
    pub(super) fn reload_rules_tree(&mut self, cx: &mut Context<Self>) {
        let effect = self.state.rules.reload_tree();
        self.run_rules_effect(effect, cx);
        cx.notify();
    }

    /// Retries loading the currently selected rule set's details.
    pub(super) fn retry_rule_set_detail(&mut self, cx: &mut Context<Self>) {
        let effect = self.state.rules.open_selected();
        self.run_rules_effect(effect, cx);
        cx.notify();
    }

    pub(super) fn select_rule_set(&mut self, key: String, cx: &mut Context<Self>) {
        if self.state.rule_editor.is_open() {
            self.leave_rule_editor_or(LeaveTarget::SelectRuleSet(key), cx);
            return;
        }
        if self.state.rule_import.is_open() {
            if self.state.rule_import.busy() {
                return;
            }
            self.state.close_rule_import_silently();
        }
        self.state.rules_compact_detail = true;
        let effect = self.state.rules.select(key);
        self.run_rules_effect(effect, cx);
        cx.notify();
    }

    pub(super) fn toggle_rule_set_enabled(&mut self, key: &str, cx: &mut Context<Self>) {
        let effect = self.state.rules.toggle_enabled(key);
        self.run_rules_effect(effect, cx);
        cx.notify();
    }

    pub(super) fn request_rule_set_delete(&mut self, key: &str, cx: &mut Context<Self>) {
        self.state.rules.request_delete(key);
        cx.notify();
    }

    pub(super) fn cancel_rule_set_delete(&mut self, cx: &mut Context<Self>) {
        self.state.rules.cancel_delete();
        cx.notify();
    }

    pub(super) fn confirm_rule_set_delete(&mut self, key: &str, cx: &mut Context<Self>) {
        let effect = self.state.rules.confirm_delete(key);
        self.run_rules_effect(effect, cx);
        cx.notify();
    }

    pub(super) fn set_rules_tab(&mut self, tab: RulesTab, cx: &mut Context<Self>) {
        if self.state.rule_editor.is_open() {
            self.leave_rule_editor_or(LeaveTarget::SwitchTab(tab), cx);
            return;
        }
        if self.state.rule_import.is_open() {
            if self.state.rule_import.busy() {
                return;
            }
            self.state.close_rule_import_silently();
        }
        self.state.rules_compact_detail = false;
        if tab != RulesTab::Categories {
            cx.emit(RulesEvent::CategoryPanel(false));
        }
        if tab == RulesTab::Categories
            && self.categories.read(cx).model().category_editor().is_some()
        {
            cx.emit(RulesEvent::CategoryPanel(true));
        }
        self.state.rules.set_active_tab(tab);
        if tab == RulesTab::Unclassified {
            self.open_unclassified_tab(cx);
        }
        cx.notify();
    }

    pub(in crate::app::shell) fn dismiss_transient(
        &mut self,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.state.rules_menu.take().is_some() {
            cx.notify();
            return true;
        }
        if self.state.rule_editor.is_open() {
            if matches!(
                self.state
                    .rule_editor
                    .session()
                    .map(|session| &session.leave_confirm),
                Some(LeaveConfirmation::Pending { .. })
            ) {
                self.cancel_leave_rule_editor(cx);
            } else {
                self.request_close_rule_editor(cx);
            }
            return true;
        }
        if self.state.rule_import.is_open() {
            self.close_rule_import(cx);
            return true;
        }
        match self.state.rules.active_tab() {
            RulesTab::Unclassified => false,
            RulesTab::Categories => self
                .categories
                .update(cx, |store, cx| store.dismiss_transient(cx)),
            _ => {
                if !matches!(
                    self.state.rules.delete_confirmation(),
                    DeleteConfirmation::Pending { .. }
                ) {
                    return false;
                }
                let effect = self.state.handle_rules_tree_key(RulesKeyAction::Cancel);
                self.run_rules_effect(effect, cx);
                cx.notify();
                true
            }
        }
    }

    /// Handles Up/Down/Enter/Space/Escape on the Rules page.
    pub(in crate::app::shell) fn handle_page_key(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if event.keystroke.key == "escape" {
            return self.dismiss_transient(window, cx);
        }
        if self.state.rule_editor.is_open()
            || self.state.rule_import.is_open()
            || matches!(
                self.state.rules.active_tab(),
                RulesTab::Unclassified | RulesTab::Categories
            )
        {
            return false;
        }
        let action = match event.keystroke.key.as_str() {
            "up" => RulesKeyAction::Move(TreeDirection::Up),
            "down" => RulesKeyAction::Move(TreeDirection::Down),
            "enter" => RulesKeyAction::Open,
            "space" | " " => RulesKeyAction::ToggleEnabled,
            _ => return false,
        };
        let effect = self.state.handle_rules_tree_key(action);
        self.run_rules_effect(effect, cx);
        cx.notify();
        true
    }

    pub(super) fn spawn_load_rule_trees(
        &mut self,
        generation: crate::model::rules::RulesGeneration,
        cx: &mut Context<Self>,
    ) {
        let shell_link = self.context.env.read(cx).link.clone();

        let Some(link) = shell_link.clone() else {
            let next = self.state.rules.apply_tree_loaded(
                generation,
                Err(LoadDataError::from(RequestCoreError::Disconnected)),
            );
            if !matches!(next, RulesEffect::None) {
                self.run_rules_effect(next, cx);
            }
            return;
        };
        cx.spawn(async move |this, cx| {
            let result = link.load_rule_trees().await;
            let _ = this.update(cx, |this, cx| {
                let next = this.state.rules.apply_tree_loaded(generation, result);
                this.run_rules_effect(next, cx);
                this.sync_rule_import_with_tree(cx);
                cx.notify();
            });
        })
        .detach();
    }

    pub(in crate::app::shell) fn run_rules_effect(
        &mut self,
        effect: RulesEffect,
        cx: &mut Context<Self>,
    ) {
        let shell_link = self.context.env.read(cx).link.clone();

        match effect {
            RulesEffect::None => {}
            RulesEffect::LoadTree { generation } => {
                self.spawn_load_rule_trees(generation, cx);
            }
            RulesEffect::LoadDetail { key, generation } => {
                let Some(link) = shell_link.clone() else {
                    self.state.rules.apply_detail_loaded(
                        generation,
                        Err(LoadDataError::from(RequestCoreError::Disconnected)),
                    );
                    return;
                };
                cx.spawn(async move |this, cx| {
                    let result = link.get_rule_set(key, RuleView::Own).await;
                    let _ = this.update(cx, |this, cx| {
                        this.state.rules.apply_detail_loaded(generation, result);
                        cx.notify();
                    });
                })
                .detach();
            }
            RulesEffect::Mutate {
                mutation,
                generation,
            } => {
                let Some(link) = shell_link.clone() else {
                    let _ = self.state.rules.apply_mutation_finished(
                        generation,
                        Err(LoadDataError::from(RequestCoreError::Disconnected)),
                    );
                    return;
                };
                cx.spawn(async move |this, cx| {
                    let result = match mutation {
                        RulesMutation::SetEnabled(request) => {
                            link.set_rule_set_enabled(request).await
                        }
                        RulesMutation::Delete(request) => link.delete_rule_set(request).await,
                    };
                    let _ = this.update(cx, |this, cx| {
                        let succeeded = result.is_ok();
                        let next = this.state.rules.apply_mutation_finished(generation, result);
                        this.run_rules_effect(next, cx);
                        if succeeded {
                            this.on_rules_mutated(cx);
                        }
                        cx.notify();
                    });
                })
                .detach();
            }
        }
    }

    /// Renders the Rules page: header with tab switch and active section (rule sets or categories).
    /// Page structure from `docs/design/redesign/src/quartz/shell.tsx::MasterDetailPage`.
    pub(in crate::app::shell) fn render_rules(
        &self,
        ui: &Widgets<'_>,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        let shell_arrangement = self.context.nav.read(cx).arrangement;
        let shell_formatter = self.context.env.read(cx).formatter;

        let space = &ui.metrics.space;
        let arrangement = shell_arrangement;
        let active_tab = self.state.rules.active_tab();
        let tree_busy = matches!(self.state.rules.tree_state(), LoadState::Loading)
            || self.state.rules.mutating() == MutationActivity::Busy;
        let categories_busy = matches!(
            self.categories.read(cx).model().categories_state(),
            LoadState::Loading
        ) || self.categories.read(cx).model().category_mutating()
            == MutationActivity::Busy;
        let tabs = [
            RulesTab::RuleSets,
            RulesTab::Categories,
            RulesTab::Unclassified,
        ];
        let tab_switch = ui.tabs(
            "rules-tab",
            [
                Tab {
                    id: "rules-tab-sets",
                    label: shell_formatter.text(Msg::RulesTabRuleSets),
                    count: None,
                },
                Tab {
                    id: "rules-tab-categories",
                    label: shell_formatter.text(Msg::RulesTabCategories),
                    count: None,
                },
                Tab {
                    id: "rules-tab-unclassified",
                    label: shell_formatter.text(Msg::RulesTabUnclassified),
                    count: None,
                },
            ],
            tabs.iter().position(|tab| *tab == active_tab).unwrap_or(0),
            |index| {
                cx.listener(move |this, _, _, cx| {
                    if let Some(tab) = tabs.get(index) {
                        this.set_rules_tab(*tab, cx);
                    }
                })
            },
        );

        let new_rule_set_button = (active_tab == RulesTab::RuleSets).then(|| {
            let content = ButtonContent::IconLabel(
                IconName::Plus,
                shell_formatter.text(Msg::RulesActionNewSet),
            );
            if tree_busy {
                ui.disabled_button("rules-new-set", Density::Standard, content)
            } else {
                ui.accent_button("rules-new-set", Density::Standard, content)
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.open_new_rule_set(cx);
                    }))
            }
        });

        let new_category_button = (active_tab == RulesTab::Categories).then(|| {
            let content = ButtonContent::IconLabel(
                IconName::Plus,
                shell_formatter.text(Msg::RulesCategoriesActionNew),
            );
            if categories_busy {
                ui.disabled_button("categories-new", Density::Standard, content)
            } else {
                ui.accent_button("categories-new", Density::Standard, content)
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.categories
                            .update(cx, |store, cx| store.open_create_category(window, cx));
                    }))
            }
        });

        let reload_button = if tree_busy {
            ui.disabled_button(
                "rules-reload",
                Density::Standard,
                ButtonContent::Icon(IconName::RefreshCw),
            )
        } else {
            ui.subtle_button(
                "rules-reload",
                Density::Standard,
                ButtonContent::Icon(IconName::RefreshCw),
            )
            .on_click(cx.listener(move |this, _, _, cx| match active_tab {
                RulesTab::RuleSets => this.reload_rules_tree(cx),
                RulesTab::Categories => this.categories.update(cx, |store, cx| store.reload(cx)),
                RulesTab::Unclassified => this.reload_unclassified(cx),
            }))
        };

        let header = ui.page_head(
            crate::app::widgets::HeaderOptions {
                title: &shell_formatter.text(Msg::RulesPageTitle),
                description: None,
                meta: None,
            },
            div()
                .flex()
                .flex_wrap()
                .items_center()
                .gap(space.s)
                .when(active_tab == RulesTab::RuleSets, |actions| {
                    actions.child(reload_button)
                })
                .children(new_rule_set_button)
                .children(new_category_button),
            Some(div().id("rules-page-tabs").child(tab_switch)),
        );

        let content = match active_tab {
            RulesTab::RuleSets => {
                let tree_pane = self.render_rules_tree_pane(ui, arrangement, cx);
                let right_pane = if self.state.rule_editor.is_open() {
                    self.state.rule_editor.render_rule_editor_pane(
                        &self.rule_editor_view(),
                        ui,
                        arrangement,
                        cx,
                    )
                } else if let Some(session) = self.state.rule_import.session() {
                    let validation = self.state.rule_editor.render_validation_state(
                        &self.rule_editor_view(),
                        ui,
                        &session.validation,
                        cx,
                    );
                    let preview = self.state.rule_editor.render_preview_state(
                        &self.rule_editor_view(),
                        ui,
                        &session.preview,
                        session.preview_range,
                        cx,
                    );
                    self.state.rule_import.render_rule_import_pane(
                        self.context.env.read(cx).formatter,
                        ui,
                        arrangement,
                        validation,
                        preview,
                        cx,
                    )
                } else {
                    self.render_rules_detail_pane(ui, arrangement, cx)
                };
                let show_detail = self.state.rules_compact_detail
                    || self.state.rule_editor.is_open()
                    || self.state.rule_import.is_open();
                let detail = div()
                    .flex()
                    .flex_col()
                    .gap(space.m)
                    .when(
                        arrangement == ChartArrangement::Stacked
                            && !self.state.rule_editor.is_open()
                            && !self.state.rule_import.is_open(),
                        |detail| {
                            detail.child(
                                ui.button(
                                    "rules-back-to-master",
                                    Density::Standard,
                                    ButtonContent::IconLabel(
                                        IconName::ChevronLeft,
                                        shell_formatter.text(Msg::RulesTreeTitle),
                                    ),
                                )
                                .on_click(cx.listener(
                                    |this, _, _, cx| {
                                        this.state.rules_compact_detail = false;
                                        cx.notify();
                                    },
                                )),
                            )
                        },
                    )
                    .child(right_pane);
                let banners = if let LoadState::Failed(error) = self.state.rules.tree_state() {
                    Some(
                        self.render_rules_error_block(
                            ui,
                            crate::app::shell::pages::rules::view::RulesErrorText {
                                title: Msg::RulesLoadFailedTitle,
                                message: Msg::RulesLoadFailedMessage,
                            },
                            error,
                            "rules-page-retry",
                            cx.listener(|this, _, _, cx| this.reload_rules_tree(cx)),
                            cx,
                        )
                        .into_any_element(),
                    )
                } else if let Some(notice) = self.state.rule_editor.stale_notice() {
                    let version = notice.current_version;
                    Some(
                        ui.info_bar(
                            InfoBarOptions {
                                style: InfoBarStyle::Caution,
                                title: Some(&shell_formatter.text(Msg::RulesEditorStaleTitle)),
                                body: &shell_formatter.text_with(
                                    Msg::RulesEditorStaleMessage,
                                    &[
                                        Arg::Name.with(
                                            self.state
                                                .rules
                                                .selected_node()
                                                .map_or("", |node| node.name.as_str()),
                                        ),
                                        Arg::Value.with(&version.to_string()),
                                    ],
                                ),
                                code: None,
                                page: true,
                            },
                            Some(
                                div()
                                    .child(
                                        ui.button(
                                            "rules-reload-conflict",
                                            Density::Compact,
                                            ButtonContent::Label(
                                                shell_formatter.text(Msg::RulesActionReload),
                                            ),
                                        )
                                        .on_click(
                                            cx.listener(|this, _, _, cx| {
                                                if this.state.rule_editor.is_open() {
                                                    this.reload_rule_editor_stale(cx);
                                                } else {
                                                    this.state.rule_editor.set_stale_notice(None);
                                                    this.reload_rules_tree(cx);
                                                }
                                            }),
                                        ),
                                    )
                                    .into_any_element(),
                            ),
                            None,
                        )
                        .into_any_element(),
                    )
                } else {
                    None
                };
                ui.master_detail_page(
                    header,
                    banners,
                    crate::app::widgets::MasterDetailOptions {
                        arrangement,
                        compact: if show_detail {
                            crate::app::widgets::CompactPane::Detail
                        } else {
                            crate::app::widgets::CompactPane::Master
                        },
                        master_width: if self.state.rule_editor.is_open()
                            || self.state.rule_import.is_open()
                        {
                            280.
                        } else {
                            TREE_PANE_WIDTH
                        },
                    },
                    tree_pane,
                    detail,
                )
            }
            RulesTab::Categories => ui
                .dashboard_page(header, None)
                .child(self.categories.clone()),
            RulesTab::Unclassified => ui
                .dashboard_page(header, None)
                .child(self.render_unclassified_section(ui, cx)),
        };

        let body = div().id("rules-scroll");
        #[cfg(feature = "preview")]
        let body = body.when_some(self.preview_scroll.as_ref(), |body, scroll| {
            body.track_scroll(scroll)
        });
        body.flex_1()
            .min_h(px(0.))
            .overflow_y_scroll()
            .child(content)
    }

    pub(super) fn render_rules_tree_pane(
        &self,
        ui: &Widgets<'_>,
        _arrangement: ChartArrangement,
        cx: &Context<Self>,
    ) -> AnyElement {
        let shell_formatter = self.context.env.read(cx).formatter;

        let space = &ui.metrics.space;
        let body = match self.state.rules.tree_state() {
            LoadState::Loading => div()
                .flex()
                .flex_col()
                .gap(space.xs)
                .children((0..SKELETON_TREE_ROWS).map(|_| {
                    ui.skeleton_block(SkeletonTone::Subtle)
                        .h(px(SKELETON_TREE_HEIGHT))
                        .w_full()
                        .rounded(ui.metrics.radius.control)
                }))
                .into_any_element(),
            LoadState::Failed(_) => div()
                .flex()
                .flex_col()
                .gap(space.m)
                .children(
                    (0..4).map(|_| ui.skeleton_block(SkeletonTone::Subtle).h(px(36.)).w_full()),
                )
                .into_any_element(),
            LoadState::Stale => self
                .render_rules_stale_block(ui, "reload-stale-tree", cx)
                .into_any_element(),
            LoadState::Ready(tree) => self.render_rules_tree_list(ui, tree, cx).into_any_element(),
        };

        let tree_busy = matches!(self.state.rules.tree_state(), LoadState::Loading)
            || self.state.rules.mutating() == MutationActivity::Busy;
        let import_content = ButtonContent::IconLabel(
            IconName::ClipboardPaste,
            shell_formatter.text(Msg::RulesActionPasteImport),
        );
        let paste_import_button = if tree_busy {
            ui.disabled_button("rules-paste-import", Density::Compact, import_content)
        } else {
            ui.button("rules-paste-import", Density::Compact, import_content)
                .on_click(cx.listener(|this, _, _, cx| {
                    this.open_rule_import(cx);
                }))
        };

        let failed = matches!(self.state.rules.tree_state(), LoadState::Failed(_));
        ui.card_with(
            "rules-tree-pane",
            crate::app::widgets::CardOptions {
                title: (!failed)
                    .then(|| shell_formatter.text(Msg::RulesTreeTitle))
                    .as_deref(),
                list: !failed,
                ..Default::default()
            },
            (!failed).then(|| paste_import_button.into_any_element()),
        )
        .w_full()
        .track_focus(&self.focus)
        .on_key_down(cx.listener(|this, event: &KeyDownEvent, window, cx| {
            if this.handle_page_key(event, window, cx) {
                cx.stop_propagation();
            }
        }))
        .child(div().p(if failed { px(0.) } else { space.xs }).child(body))
        .into_any_element()
    }

    pub(super) fn render_rules_tree_list(
        &self,
        ui: &Widgets<'_>,
        tree: &RuleTree,
        cx: &Context<Self>,
    ) -> Div {
        let shell_formatter = self.context.env.read(cx).formatter;

        let space = &ui.metrics.space;
        let rows = self.state.visible_rule_rows(tree);
        let mut container = div().flex().flex_col().gap(space.xxs);

        if tree.truncated {
            container = container.child(
                crate::app::shell::pages::rules::view::render_truncated_notice(
                    shell_formatter,
                    ui,
                    Msg::RulesTreeTruncated,
                    tree.node_count(),
                ),
            );
        }

        if rows.is_empty() {
            return container.child(
                div()
                    .p(space.s)
                    .ramp(ui, Ramp::Body)
                    .text_color(ui.palette.text_secondary)
                    .child(shell_formatter.text(Msg::RulesTreeEmpty)),
            );
        }

        container.children(
            rows.into_iter()
                .enumerate()
                .map(|(index, row)| self.render_tree_row(ui, index, row, cx)),
        )
    }

    pub(super) fn render_tree_row(
        &self,
        ui: &Widgets<'_>,
        index: usize,
        row: FlatTreeRow<'_>,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        let shell_formatter = self.context.env.read(cx).formatter;

        let node = row.node;
        let palette = ui.palette;
        let space = &ui.metrics.space;
        let selected = self.state.rules.selected_key() == Some(node.key.as_str());
        let effective = node.enablement.is_effective();
        let indent = tree_indent(row.depth);
        let row_height = px(TREE_ROW_MIN_HEIGHT);
        let title_color = if effective {
            palette.text_primary
        } else {
            palette.text_secondary
        };
        let meta_color = palette.text_secondary;

        let mut badges = div().flex().flex_wrap().items_center().gap(space.xs);
        for warning in &node.warnings {
            let (msg, tone) = match warning.code {
                RuleWarningCode::TargetDeleted => {
                    (Msg::RulesWarningTargetDeleted, BadgeTone::Critical)
                }
                RuleWarningCode::Conflict => (Msg::RulesWarningConflict, BadgeTone::Caution),
            };
            badges = badges.child(badge(ui, shell_formatter.text(msg), tone));
        }
        let toggle_key = node.key.clone();
        let toggle = div().w(px(24.)).flex_shrink_0().when(
            node.source == RuleSetSource::Builtin || !node.children.is_empty(),
            |toggle| {
                toggle.child(
                    ui.subtle_button(
                        ("rules-tree-toggle", index),
                        Density::Compact,
                        ButtonContent::Icon(
                            if node.children.is_empty()
                                || self.state.rules_collapsed.contains(&node.key)
                            {
                                IconName::ChevronRight
                            } else {
                                IconName::ChevronDown
                            },
                        ),
                    )
                    .on_click(cx.listener(move |this, _, _, cx| {
                        cx.stop_propagation();
                        if !this.state.rules_collapsed.remove(&toggle_key) {
                            this.state.rules_collapsed.insert(toggle_key.clone());
                        }
                        cx.notify();
                    })),
                )
            },
        );
        let key = node.key.clone();
        div()
            .id(("rules-tree-row", index))
            .relative()
            .flex()
            .flex_row()
            .items_start()
            .gap(space.s)
            .min_h(row_height)
            .pl(px(indent) + space.xs)
            .pr(space.s)
            .py(px(6.))
            .rounded(ui.metrics.radius.control)
            .cursor_pointer()
            .when(selected, |item| {
                item.bg(palette.fill_subtle_hover).child(
                    ui.indicator_bar(palette.accent_fill, row_height)
                        .top(gpui_kit::relative(0.5))
                        .mt(-ui.metrics.layout.indicator_height / 2.),
                )
            })
            .when(!selected, |item| item.hover(ui.subtle_hover()))
            .on_click(cx.listener(move |this, _, window, cx| {
                window.focus(&this.focus, cx);
                this.select_rule_set(key.clone(), cx);
            }))
            .child(toggle)
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_w(px(0.))
                    .gap_0()
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap(space.xs)
                            .min_w(px(0.))
                            .child(
                                div()
                                    .min_w(px(0.))
                                    .overflow_hidden()
                                    .whitespace_nowrap()
                                    .text_ellipsis()
                                    .ramp(ui, Ramp::Body)
                                    .text_color(title_color)
                                    .child(shell_formatter.rule_set_name(&node.key, &node.name)),
                            )
                            .when(!effective, |header| {
                                header.child(ui.chip(
                                    ChipTone::Muted,
                                    shell_formatter.text(Msg::RulesBadgeDisabled),
                                ))
                            })
                            .when(node.source == RuleSetSource::Builtin, |header| {
                                header.child(badge(
                                    ui,
                                    shell_formatter.text(Msg::RulesSourceBuiltin),
                                    BadgeTone::Neutral,
                                ))
                            }),
                    )
                    .child(
                        div()
                            .overflow_hidden()
                            .whitespace_nowrap()
                            .text_ellipsis()
                            .ramp(ui, Ramp::Caption)
                            .font(ui.mono_font())
                            .text_color(meta_color)
                            .child(node.key.clone()),
                    )
                    .child(
                        div()
                            .ramp(ui, Ramp::Caption)
                            .text_color(palette.text_tertiary)
                            .child(format!(
                                "{} · {}{}",
                                shell_formatter.text(rule_kind_msg(node.kind)),
                                shell_formatter.text_with(
                                    Msg::RulesVersion,
                                    &[Arg::Value.with(&node.version.to_string())],
                                ),
                                if node.source == RuleSetSource::Builtin
                                    && node.kind == AuthoredRuleKind::Classification
                                {
                                    shell_formatter.text_with(
                                        Msg::RulesTreeEntryCount,
                                        &[Arg::Count.with(&node.counts.added.to_string())],
                                    )
                                } else if node.source == RuleSetSource::User
                                    && node.enablement.is_effective()
                                {
                                    format!(
                                        "  +{} ~{} −{}",
                                        node.counts.added,
                                        node.counts.overridden,
                                        node.counts.disabled
                                    )
                                } else {
                                    String::new()
                                },
                            )),
                    )
                    .when(!node.warnings.is_empty(), |body| body.child(badges)),
            )
    }

    pub(in crate::app::shell::pages::rules) fn render_rules_error_block<L>(
        &self,
        ui: &Widgets<'_>,
        text: RulesErrorText,
        error: &LoadDataError,
        retry_id: &'static str,
        on_retry: L,
        cx: &gpui_kit::App,
    ) -> Div
    where
        L: Fn(&gpui_kit::ClickEvent, &mut gpui_kit::Window, &mut gpui_kit::App) + 'static,
    {
        let shell_formatter = self.context.env.read(cx).formatter;

        let RulesErrorText { title, message } = text;

        let title_text = if title == Msg::RulesDetailFailedTitle {
            let name = self
                .state
                .rules
                .selected_node()
                .map(|node| shell_formatter.rule_set_name(&node.key, &node.name))
                .unwrap_or_default();
            shell_formatter.text_with(title, &[Arg::Name.with(&name)])
        } else {
            shell_formatter.text(title)
        };
        ui.info_bar(
            InfoBarOptions {
                style: InfoBarStyle::Critical,
                title: Some(&title_text),
                body: &shell_formatter.text(message),
                code: Some(&error.code().to_string()),
                page: title == Msg::RulesLoadFailedTitle,
            },
            Some(
                div()
                    .child(
                        ui.button(
                            retry_id,
                            Density::Compact,
                            ButtonContent::Label(shell_formatter.text(Msg::RetryDay)),
                        )
                        .on_click(on_retry),
                    )
                    .into_any_element(),
            ),
            None,
        )
    }

    pub(super) fn render_rules_stale_block(
        &self,
        ui: &Widgets<'_>,
        button_id: &'static str,
        cx: &Context<Self>,
    ) -> Div {
        let shell_formatter = self.context.env.read(cx).formatter;

        let space = &ui.metrics.space;
        div()
            .flex()
            .flex_col()
            .gap(space.s)
            .p(space.s)
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(space.s)
                    .child(ui.icon(
                        IconName::TriangleAlert,
                        Density::Standard,
                        ui.palette.status_caution,
                    ))
                    .child(
                        div()
                            .ramp(ui, Ramp::BodyStrong)
                            .text_color(ui.palette.text_primary)
                            .child(shell_formatter.text(Msg::RulesStaleTitle)),
                    ),
            )
            .child(
                div()
                    .ramp(ui, Ramp::Body)
                    .text_color(ui.palette.text_secondary)
                    .child(shell_formatter.text(Msg::RulesStaleMessage)),
            )
            .child(
                div().child(
                    ui.button(
                        button_id,
                        Density::Compact,
                        ButtonContent::Label(shell_formatter.text(Msg::RulesActionReload)),
                    )
                    .on_click(cx.listener(|this, _, _, cx| this.reload_rules_tree(cx))),
                ),
            )
    }
}

const fn rule_kind_msg(kind: AuthoredRuleKind) -> Msg {
    match kind {
        AuthoredRuleKind::Classification => Msg::RulesKindClassification,
        AuthoredRuleKind::Extraction => Msg::RulesKindExtraction,
        AuthoredRuleKind::Privacy => Msg::RulesKindPrivacy,
        AuthoredRuleKind::PolicyCheck => Msg::PolicyRuleKind,
    }
}

pub(in crate::app::shell) fn render_truncated_notice(
    formatter: crate::format::Formatter,
    ui: &Widgets<'_>,
    msg: Msg,
    count: usize,
) -> Div {
    let space = &ui.metrics.space;
    div()
        .flex()
        .flex_row()
        .items_center()
        .gap(space.xs)
        .px(space.s)
        .py(space.xs)
        .rounded(ui.metrics.radius.control)
        .bg(ui.palette.fill_subtle_hover)
        .ramp(ui, Ramp::Caption)
        .text_color(ui.palette.text_secondary)
        .child(ui.icon(
            IconName::TriangleAlert,
            Density::Compact,
            ui.palette.status_caution,
        ))
        .child(formatter.text_with(msg, &[Arg::Count.with(&count.to_string())]))
}

pub(in crate::app::shell) fn badge(ui: &Widgets<'_>, text: String, tone: BadgeTone) -> Div {
    let palette = ui.palette;
    let high_contrast = palette.contrast == ContrastMode::High;
    let (bg, fg) = match tone {
        BadgeTone::Neutral => {
            if high_contrast {
                (palette.bg_base, palette.text_primary)
            } else {
                (palette.fill_subtle_hover, palette.text_secondary)
            }
        }
        BadgeTone::Accent => (palette.accent_fill, palette.text_on_accent),
        BadgeTone::Caution => {
            if high_contrast {
                (palette.status_caution_bg, palette.text_primary)
            } else {
                (palette.status_caution_bg, palette.status_caution)
            }
        }
        BadgeTone::Critical => {
            if high_contrast {
                (palette.status_critical_bg, palette.text_primary)
            } else {
                (palette.status_critical_bg, palette.status_critical)
            }
        }
    };
    div()
        .flex_shrink_0()
        .px(px(BADGE_PADDING_X))
        .py(px(BADGE_PADDING_Y))
        .rounded(ui.metrics.radius.control)
        .bg(bg)
        .when(high_contrast, |pill| {
            pill.border_1().border_color(palette.stroke_card)
        })
        .ramp(ui, Ramp::Caption)
        .text_color(fg)
        .child(text)
}
