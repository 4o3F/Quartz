//! Rule-set browsing, detail, enablement and confirmed deletion.

use gpui_kit::{
    AnyElement, AppContext as _, Context, Div, InteractiveElement as _, IntoElement, KeyDownEvent,
    ParentElement as _, StatefulInteractiveElement as _, Styled as _, Window, anchored,
    assets::IconName, div, prelude::FluentBuilder as _, px,
};
use quartz_protocol::{
    ErrorKind,
    rules::{RuleEntryKind, RuleEntryState, RuleKind, RuleSetSource, RuleView, RuleWarningCode},
};

use super::{rules_host::RulesEvent, rules_screen::RulesScreen};
use crate::{
    app::{
        metrics::{Density, Ramp},
        tokens::ContrastMode,
        widgets::{
            ButtonContent, ChipTone, ControlState, InfoBarOptions, InfoBarStyle, MenuItem,
            RampExt as _, SkeletonTone, Tab, Widgets,
        },
    },
    format::{Arg, Msg},
    layout::ChartArrangement,
    link::{LoadDataError, LoadDataErrorCode, RequestCoreError},
    model::{
        DeleteConfirmation, FlatTreeRow, LeaveConfirmation, LeaveTarget, LoadState,
        MutationActivity, NodeEnablement, ResolvedCategory, RuleEntryDetail, RuleSetDetail,
        RuleSetEnablement, RuleTree, RuleTreeNode, RulesEffect, RulesKeyAction, RulesMutation,
        RulesTab, TreeDirection,
    },
};

/// Master width from `docs/design/redesign/src/quartz/shell.tsx::MasterDetailPage`.
const TREE_PANE_WIDTH: f32 = 340.;
/// Horizontal indentation per tree depth level.
const TREE_INDENT_STEP: f32 = 20.;
/// Maximum tree depth applied to horizontal indentation so deep user trees stay readable.
pub(super) const MAX_INDENT_DEPTH: usize = 6;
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

/// Whether a key-down event was consumed by the Rules page.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum KeyHandled {
    Handled,
    Ignored,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum BadgeTone {
    Neutral,
    Accent,
    Caution,
    Critical,
}

#[derive(Debug, Clone)]
pub(super) enum RulesMenu {
    RuleSet {
        key: String,
        position: gpui_kit::Point<gpui_kit::Pixels>,
    },
}

pub(super) fn tree_indent(depth: usize) -> f32 {
    f32::from(u16::try_from(depth.min(MAX_INDENT_DEPTH)).unwrap_or(0)) * TREE_INDENT_STEP
}

impl RulesScreen {
    pub(super) fn render_rules_menu(
        &self,
        ui: &Widgets<'_>,
        cx: &Context<Self>,
    ) -> Option<AnyElement> {
        if !self.active {
            return None;
        }
        let menu = self.state.rules_menu.clone()?;
        let (position, actions) = match &menu {
            RulesMenu::RuleSet { key, position } => {
                let node = self.state.rules.tree()?.find(key)?;
                let writable = node.source == RuleSetSource::User
                    && self.state.rules.mutating() == MutationActivity::Idle;
                (
                    *position,
                    vec![
                        (
                            if node.self_enablement == RuleSetEnablement::Enabled {
                                Msg::RulesActionDisable
                            } else {
                                Msg::RulesActionEnable
                            },
                            writable,
                        ),
                        (Msg::RulesActionDelete, writable && node.children.is_empty()),
                    ],
                )
            }
        };
        Some(
            anchored()
                .position(position)
                .snap_to_window_with_margin(ui.metrics.space.s)
                .child(
                    ui.menu()
                        .id("rules-action-menu")
                        .w(px(200.))
                        .occlude()
                        .on_mouse_down_out(cx.listener(
                            |this, _: &gpui_kit::MouseDownEvent, _, cx| {
                                this.state.rules_menu = None;
                                cx.notify();
                            },
                        ))
                        .children(actions.into_iter().enumerate().map(
                            |(index, (label, enabled))| {
                                let action = menu.clone();
                                ui.menu_item(
                                    format!("rules-menu-{index}"),
                                    MenuItem {
                                        label: &self.formatter.text(label),
                                        state: if enabled {
                                            ControlState::Rest
                                        } else {
                                            ControlState::Disabled
                                        },
                                        ..Default::default()
                                    },
                                )
                                .on_click(cx.listener(
                                    move |this, _, _, cx| {
                                        this.state.rules_menu = None;
                                        if !enabled {
                                            cx.notify();
                                            return;
                                        }
                                        match &action {
                                            RulesMenu::RuleSet { key, .. } => {
                                                if index == 0 {
                                                    this.toggle_rule_set_enabled(key, cx);
                                                } else {
                                                    this.request_rule_set_delete(key, cx);
                                                }
                                            }
                                        }
                                    },
                                ))
                            },
                        )),
                )
                .into_any_element(),
        )
    }

    /// Starts loading the rule-set tree when opening the Rules page.
    pub(super) fn open_rules_page(&mut self, cx: &mut Context<Self>) {
        cx.emit(RulesEvent::CategoryPanel(false));
        let effect = self.state.rules.open();
        self.run_rules_effect(effect, cx);
        self.categories.update(cx, |store, cx| store.open(cx));
        if self.state.rules.active_tab() == RulesTab::Unclassified {
            self.open_unclassified_tab(cx);
        }
    }

    /// Reloads the rule-set tree on explicit user request.
    fn reload_rules_tree(&mut self, cx: &mut Context<Self>) {
        let effect = self.state.rules.reload_tree();
        self.run_rules_effect(effect, cx);
        cx.notify();
    }

    /// Retries loading the currently selected rule set's details.
    fn retry_rule_set_detail(&mut self, cx: &mut Context<Self>) {
        let effect = self.state.rules.open_selected();
        self.run_rules_effect(effect, cx);
        cx.notify();
    }

    fn select_rule_set(&mut self, key: String, cx: &mut Context<Self>) {
        if self.state.rule_editor.is_open() {
            self.leave_rule_editor_or(LeaveTarget::SelectRuleSet(key), cx);
            return;
        }
        if self.state.rule_import.is_open() {
            if self
                .state
                .rule_import
                .session()
                .is_some_and(|session| session.importing == MutationActivity::Busy)
            {
                return;
            }
            self.state.close_rule_import_silently();
        }
        self.state.rules_compact_detail = true;
        let effect = self.state.rules.select(key);
        self.run_rules_effect(effect, cx);
        cx.notify();
    }

    fn toggle_rule_set_enabled(&mut self, key: &str, cx: &mut Context<Self>) {
        let effect = self.state.rules.toggle_enabled(key);
        self.run_rules_effect(effect, cx);
        cx.notify();
    }

    fn request_rule_set_delete(&mut self, key: &str, cx: &mut Context<Self>) {
        self.state.rules.request_delete(key);
        cx.notify();
    }

    fn cancel_rule_set_delete(&mut self, cx: &mut Context<Self>) {
        self.state.rules.cancel_delete();
        cx.notify();
    }

    fn confirm_rule_set_delete(&mut self, key: &str, cx: &mut Context<Self>) {
        let effect = self.state.rules.confirm_delete(key);
        self.run_rules_effect(effect, cx);
        cx.notify();
    }

    fn set_rules_tab(&mut self, tab: RulesTab, cx: &mut Context<Self>) {
        if self.state.rule_editor.is_open() {
            self.leave_rule_editor_or(LeaveTarget::SwitchTab(tab), cx);
            return;
        }
        if self.state.rule_import.is_open() {
            if self
                .state
                .rule_import
                .session()
                .is_some_and(|session| session.importing == MutationActivity::Busy)
            {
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

    /// Handles Up/Down/Enter/Space/Escape on the Rules page.
    pub(super) fn handle_rules_key(
        &mut self,
        event: &KeyDownEvent,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) -> KeyHandled {
        if event.keystroke.key == "escape" && self.state.rules_menu.take().is_some() {
            cx.notify();
            return KeyHandled::Handled;
        }
        if self.state.rule_editor.is_open() {
            if event.keystroke.key == "escape" {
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
                return KeyHandled::Handled;
            }
            return KeyHandled::Ignored;
        }
        if self.state.rule_import.is_open() {
            if event.keystroke.key == "escape" {
                self.close_rule_import(cx);
                return KeyHandled::Handled;
            }
            return KeyHandled::Ignored;
        }
        if self.state.rules.active_tab() == RulesTab::Unclassified {
            return KeyHandled::Ignored;
        }
        if self.state.rules.active_tab() == RulesTab::Categories {
            return self
                .categories
                .update(cx, |store, cx| store.handle_key(event, cx));
        }
        let action = match event.keystroke.key.as_str() {
            "up" => RulesKeyAction::Move(TreeDirection::Up),
            "down" => RulesKeyAction::Move(TreeDirection::Down),
            "enter" => RulesKeyAction::Open,
            "space" | " " => RulesKeyAction::ToggleEnabled,
            "escape" => {
                if matches!(
                    self.state.rules.delete_confirmation(),
                    DeleteConfirmation::Pending { .. }
                ) {
                    RulesKeyAction::Cancel
                } else {
                    return KeyHandled::Ignored;
                }
            }
            _ => return KeyHandled::Ignored,
        };
        let effect = self.state.handle_rules_tree_key(action);
        self.run_rules_effect(effect, cx);
        cx.notify();
        KeyHandled::Handled
    }

    fn spawn_load_rule_trees(
        &mut self,
        generation: crate::model::rules::RulesGeneration,
        cx: &mut Context<Self>,
    ) {
        let Some(link) = self.link.clone() else {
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

    pub(super) fn run_rules_effect(&mut self, effect: RulesEffect, cx: &mut Context<Self>) {
        match effect {
            RulesEffect::None => {}
            RulesEffect::LoadTree { generation } => {
                self.spawn_load_rule_trees(generation, cx);
            }
            RulesEffect::LoadDetail { key, generation } => {
                let Some(link) = self.link.clone() else {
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
                let Some(link) = self.link.clone() else {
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
    pub(super) fn render_rules(&self, ui: &Widgets<'_>, cx: &Context<Self>) -> impl IntoElement {
        let space = &ui.metrics.space;
        let arrangement = self.arrangement;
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
                    label: self.formatter.text(Msg::RulesTabRuleSets),
                    count: None,
                },
                Tab {
                    id: "rules-tab-categories",
                    label: self.formatter.text(Msg::RulesTabCategories),
                    count: None,
                },
                Tab {
                    id: "rules-tab-unclassified",
                    label: self.formatter.text(Msg::RulesTabUnclassified),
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
                self.formatter.text(Msg::RulesActionNewSet),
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
                self.formatter.text(Msg::RulesCategoriesActionNew),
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
                title: &self.formatter.text(Msg::RulesPageTitle),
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
                    self.render_rule_editor_pane(ui, arrangement, cx)
                } else if self.state.rule_import.is_open() {
                    self.render_rule_import_pane(ui, arrangement, cx)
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
                                        self.formatter.text(Msg::RulesTreeTitle),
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
                #[cfg(not(feature = "preview"))]
                let preview_conflict = false;
                #[cfg(feature = "preview")]
                let preview_conflict = self.preview_conflict;
                let banners = if let LoadState::Failed(error) = self.state.rules.tree_state() {
                    Some(
                        self.render_rules_error_block(
                            ui,
                            Msg::RulesLoadFailedTitle,
                            Msg::RulesLoadFailedMessage,
                            error,
                            "rules-page-retry",
                            cx.listener(|this, _, _, cx| this.reload_rules_tree(cx)),
                        )
                        .into_any_element(),
                    )
                } else if preview_conflict
                    || self
                        .state
                        .rule_editor
                        .session()
                        .is_some_and(|session| session.stale_notice.is_some())
                {
                    let version = self
                        .state
                        .rule_editor
                        .session()
                        .and_then(|session| session.stale_notice)
                        .map_or(4, |notice| notice.current_version);
                    Some(
                        ui.info_bar(
                            InfoBarOptions {
                                style: InfoBarStyle::Caution,
                                title: Some(&self.formatter.text(Msg::RulesEditorStaleTitle)),
                                body: &self.formatter.text_with(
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
                                                self.formatter.text(Msg::RulesActionReload),
                                            ),
                                        )
                                        .on_click(
                                            cx.listener(|this, _, _, cx| {
                                                if this.state.rule_editor.is_open() {
                                                    this.reload_rule_editor_stale(cx);
                                                } else {
                                                    #[cfg(feature = "preview")]
                                                    {
                                                        this.preview_conflict = false;
                                                    }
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

        div()
            .id("rules-scroll")
            .when_some(self.preview_scroll.as_ref(), |body, scroll| {
                body.track_scroll(scroll)
            })
            .flex_1()
            .min_h(px(0.))
            .overflow_y_scroll()
            .child(content)
    }

    fn render_rules_tree_pane(
        &self,
        ui: &Widgets<'_>,
        _arrangement: ChartArrangement,
        cx: &Context<Self>,
    ) -> AnyElement {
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
            self.formatter.text(Msg::RulesActionPasteImport),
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
                    .then(|| self.formatter.text(Msg::RulesTreeTitle))
                    .as_deref(),
                list: !failed,
                ..Default::default()
            },
            (!failed).then(|| paste_import_button.into_any_element()),
        )
        .w_full()
        .track_focus(&self.focus)
        .on_key_down(cx.listener(|this, event: &KeyDownEvent, window, cx| {
            if this.handle_rules_key(event, window, cx) == KeyHandled::Handled {
                cx.stop_propagation();
            }
        }))
        .child(div().p(if failed { px(0.) } else { space.xs }).child(body))
        .into_any_element()
    }

    fn render_rules_tree_list(&self, ui: &Widgets<'_>, tree: &RuleTree, cx: &Context<Self>) -> Div {
        let space = &ui.metrics.space;
        let rows = self.state.visible_rule_rows(tree);
        let mut container = div().flex().flex_col().gap(space.xxs);

        if tree.truncated {
            container = container.child(super::rules::render_truncated_notice(
                self.formatter,
                ui,
                Msg::RulesTreeTruncated,
                tree.node_count(),
            ));
        }

        if rows.is_empty() {
            return container.child(
                div()
                    .p(space.s)
                    .ramp(ui, Ramp::Body)
                    .text_color(ui.palette.text_secondary)
                    .child(self.formatter.text(Msg::RulesTreeEmpty)),
            );
        }

        container.children(
            rows.into_iter()
                .enumerate()
                .map(|(index, row)| self.render_tree_row(ui, index, row, cx)),
        )
    }

    fn render_tree_row(
        &self,
        ui: &Widgets<'_>,
        index: usize,
        row: FlatTreeRow<'_>,
        cx: &Context<Self>,
    ) -> impl IntoElement {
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
            badges = badges.child(badge(ui, self.formatter.text(msg), tone));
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
                                    .child(self.formatter.rule_set_name(&node.key, &node.name)),
                            )
                            .when(!effective, |header| {
                                header.child(ui.chip(
                                    ChipTone::Muted,
                                    self.formatter.text(Msg::RulesBadgeDisabled),
                                ))
                            })
                            .when(node.source == RuleSetSource::Builtin, |header| {
                                header.child(badge(
                                    ui,
                                    self.formatter.text(Msg::RulesSourceBuiltin),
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
                                self.formatter.text(rule_kind_msg(node.kind)),
                                self.formatter.text_with(
                                    Msg::RulesVersion,
                                    &[Arg::Value.with(&node.version.to_string())],
                                ),
                                if node.source == RuleSetSource::Builtin
                                    && node.kind == RuleKind::Classification
                                {
                                    self.formatter.text_with(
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

    fn render_rules_detail_pane(
        &self,
        ui: &Widgets<'_>,
        arrangement: ChartArrangement,
        cx: &Context<Self>,
    ) -> AnyElement {
        let space = &ui.metrics.space;
        let card =
            ui.card()
                .flex()
                .flex_col()
                .gap(space.m)
                .p(space.l)
                .map(|card| match arrangement {
                    ChartArrangement::SideBySide => card.flex_1().min_w(px(0.)),
                    ChartArrangement::Stacked => card.w_full(),
                });

        if matches!(self.state.rules.tree_state(), LoadState::Failed(_)) {
            return card
                .child(
                    ui.skeleton_block(SkeletonTone::Subtle)
                        .w(px(180.))
                        .h(px(28.)),
                )
                .child(
                    ui.skeleton_block(SkeletonTone::Subtle)
                        .w(gpui_kit::relative(0.6))
                        .h(px(14.)),
                )
                .child(ui.skeleton_block(SkeletonTone::Subtle).w_full().h(px(120.)))
                .into_any_element();
        }
        let Some(node) = self.state.rules.selected_node() else {
            return card
                .child(
                    div()
                        .ramp(ui, Ramp::Body)
                        .text_color(ui.palette.text_secondary)
                        .child(self.formatter.text(Msg::RulesDetailSelectPrompt)),
                )
                .into_any_element();
        };

        let detail_meta = match self.state.rules.detail_state() {
            LoadState::Ready(detail) => Some(detail),
            LoadState::Loading | LoadState::Failed(_) | LoadState::Stale => None,
        };

        let header = self.render_detail_header(ui, node, detail_meta, cx);
        let notices = self.render_detail_notices(ui, node, cx);

        let body = match self.state.rules.detail_state() {
            LoadState::Loading => div()
                .flex()
                .flex_col()
                .gap(space.s)
                .child(
                    div()
                        .ramp(ui, Ramp::Caption)
                        .text_color(ui.palette.text_secondary)
                        .child(self.formatter.text(Msg::RulesDetailLoading)),
                )
                .children((0..SKELETON_DETAIL_ROWS).map(|_| {
                    ui.skeleton_block(SkeletonTone::Subtle)
                        .h(px(SKELETON_DETAIL_HEIGHT))
                        .w_full()
                        .rounded(ui.metrics.radius.control)
                }))
                .into_any_element(),
            LoadState::Failed(error) => self
                .render_rules_error_block(
                    ui,
                    Msg::RulesDetailFailedTitle,
                    if error.is_busy() {
                        Msg::DayBusy
                    } else {
                        Msg::RulesDetailFailedMessage
                    },
                    error,
                    "retry-rules-detail",
                    cx.listener(|this, _, _, cx| this.retry_rule_set_detail(cx)),
                )
                .into_any_element(),
            LoadState::Stale => self
                .render_rules_stale_block(ui, "reload-stale-detail", cx)
                .into_any_element(),
            LoadState::Ready(detail) => self
                .render_detail_entries(ui, node, detail, cx)
                .into_any_element(),
        };

        div()
            .flex()
            .flex_col()
            .gap(ui.metrics.rhythm.card_gap)
            .when(
                !matches!(self.state.rules.detail_state(), LoadState::Failed(_)),
                |column| column.child(card.child(header).children(notices)),
            )
            .child(body)
            .into_any_element()
    }

    fn render_detail_header(
        &self,
        ui: &Widgets<'_>,
        node: &RuleTreeNode,
        detail: Option<&RuleSetDetail>,
        cx: &Context<Self>,
    ) -> Div {
        let space = &ui.metrics.space;
        let busy = self.state.rules.mutating() == MutationActivity::Busy;
        let version = detail.map_or(node.version, |detail| detail.version);
        let key = node.key.clone();
        let kind = node.kind;
        let edit = (node.source == RuleSetSource::User).then(|| {
            let content = ButtonContent::IconLabel(
                IconName::Pencil,
                self.formatter.text(Msg::RulesActionEdit),
            );
            if busy || version == 0 {
                ui.disabled_button("rules-edit", Density::Standard, content)
            } else {
                ui.button("rules-edit", Density::Standard, content)
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.open_edit_rule_set(key.clone(), kind, version, cx)
                    }))
            }
        });
        let menu_key = node.key.clone();
        let more = ui
            .subtle_button(
                "rules-more",
                Density::Standard,
                ButtonContent::Icon(IconName::Ellipsis),
            )
            .on_click(cx.listener(move |this, _, window, cx| {
                this.state.rules_menu = Some(RulesMenu::RuleSet {
                    key: menu_key.clone(),
                    position: window.mouse_position(),
                });
                cx.notify();
            }));
        let diff = format!(
            "+{} {} · ~{} {} · −{} {}",
            node.counts.added,
            self.formatter.text(Msg::RulesEntryKindRule),
            node.counts.overridden,
            self.formatter.text(Msg::RulesEntryKindOverride),
            node.counts.disabled,
            self.formatter.text(Msg::RulesEntryKindDisable)
        );
        let metadata = [
            (
                Msg::RulesMetaSource,
                self.formatter
                    .text(if node.source == RuleSetSource::Builtin {
                        Msg::RulesSourceBuiltin
                    } else {
                        Msg::RulesSourceUser
                    }),
            ),
            (
                Msg::RulesMetaKind,
                self.formatter.text(rule_kind_msg(node.kind)),
            ),
            (Msg::RulesMetaVersion, format!("v{version}")),
            (
                Msg::RulesEditorParentLabel,
                node.parent.clone().unwrap_or_else(|| "—".into()),
            ),
            (Msg::RulesMetaDiff, diff),
        ];
        div()
            .flex()
            .flex_col()
            .gap(space.l)
            .child(
                div()
                    .flex()
                    .items_start()
                    .gap(space.s)
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .flex_1()
                            .gap(space.xxs)
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(space.s)
                                    .child(div().ramp(ui, Ramp::Subtitle).child(
                                        self.formatter.rule_set_name(
                                            &node.key,
                                            detail.map_or(node.name.as_str(), |d| d.name.as_str()),
                                        ),
                                    ))
                                    .child(ui.chip(
                                        if node.enablement.is_effective() {
                                            ChipTone::Success
                                        } else {
                                            ChipTone::Muted
                                        },
                                        self.formatter.text(if node.enablement.is_effective() {
                                            Msg::RulesEntryStateEffective
                                        } else {
                                            Msg::RulesBadgeDisabled
                                        }),
                                    )),
                            )
                            .child(
                                div()
                                    .ramp(ui, Ramp::Caption)
                                    .font(ui.mono_font())
                                    .text_color(ui.palette.text_secondary)
                                    .child(node.key.clone()),
                            ),
                    )
                    .children(edit)
                    .child(more),
            )
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap_x(space.xxl)
                    .gap_y(space.s)
                    .children(metadata.into_iter().map(|(label, value)| {
                        div()
                            .flex()
                            .flex_col()
                            .child(
                                div()
                                    .ramp(ui, Ramp::Caption)
                                    .text_color(ui.palette.text_secondary)
                                    .child(self.formatter.text(label)),
                            )
                            .child(
                                div()
                                    .ramp(
                                        ui,
                                        if label == Msg::RulesEditorParentLabel {
                                            Ramp::Caption
                                        } else {
                                            Ramp::Body
                                        },
                                    )
                                    .when(label == Msg::RulesEditorParentLabel, |value| {
                                        value.font(ui.mono_font())
                                    })
                                    .child(value),
                            )
                    })),
            )
    }

    fn render_detail_notices(
        &self,
        ui: &Widgets<'_>,
        node: &RuleTreeNode,
        cx: &Context<Self>,
    ) -> Vec<AnyElement> {
        let space = &ui.metrics.space;
        let mut notices = Vec::new();

        if let DeleteConfirmation::Pending { key } = self.state.rules.delete_confirmation()
            && key == &node.key
        {
            let colors = ui.info_bar_colors(InfoBarStyle::Critical);
            let confirm_key = node.key.clone();
            notices.push(
                ui.card()
                    .flex()
                    .flex_row()
                    .flex_wrap()
                    .items_center()
                    .justify_between()
                    .gap(space.s)
                    .p(space.m)
                    .bg(colors.background)
                    .border_color(colors.border)
                    .text_color(colors.foreground)
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap(space.s)
                            .flex_1()
                            .min_w(px(0.))
                            .child(ui.icon(IconName::TriangleAlert, Density::Compact, colors.icon))
                            .child(div().ramp(ui, Ramp::BodyStrong).child(
                                self.formatter.text_with(
                                    Msg::RulesActionDeleteConfirmPrompt,
                                    &[Arg::Name.with(&node.key)],
                                ),
                            )),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap(space.s)
                            .child(
                                ui.accent_button(
                                    "rules-delete-confirm",
                                    Density::Compact,
                                    ButtonContent::IconLabel(
                                        IconName::Check,
                                        self.formatter.text(Msg::RulesActionDeleteConfirm),
                                    ),
                                )
                                .on_click(cx.listener(
                                    move |this, _, _, cx| {
                                        this.confirm_rule_set_delete(&confirm_key, cx);
                                    },
                                )),
                            )
                            .child(
                                ui.button(
                                    "rules-delete-cancel",
                                    Density::Compact,
                                    ButtonContent::IconLabel(
                                        IconName::Close,
                                        self.formatter.text(Msg::RulesActionCancel),
                                    ),
                                )
                                .on_click(cx.listener(
                                    |this, _, _, cx| {
                                        this.cancel_rule_set_delete(cx);
                                    },
                                )),
                            ),
                    )
                    .into_any_element(),
            );
        }

        if let Some(notice) = self.state.rules.mutation_notice() {
            let message = match notice.error.code() {
                LoadDataErrorCode::Protocol(ErrorKind::RuleSetReadOnly { .. }) => {
                    Msg::RulesMutationFailedReadonly
                }
                LoadDataErrorCode::Protocol(ErrorKind::RuleSetHasChildren { .. }) => {
                    Msg::RulesMutationFailedHasChildren
                }
                LoadDataErrorCode::Protocol(ErrorKind::RuleSetNotFound { .. }) => {
                    Msg::RulesMutationFailedNotFound
                }
                _ => Msg::RulesMutationFailedGeneric,
            };
            let colors = ui.info_bar_colors(InfoBarStyle::Critical);
            notices.push(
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
                            .flex_1()
                            .min_w(px(0.))
                            .gap(space.xxs)
                            .child(
                                div()
                                    .ramp(ui, Ramp::Body)
                                    .child(self.formatter.text(message)),
                            )
                            .child(
                                div()
                                    .ramp(ui, Ramp::Caption)
                                    .font(ui.mono_font())
                                    .text_color(colors.secondary)
                                    .child(notice.error.code().to_string()),
                            ),
                    )
                    .into_any_element(),
            );
        }

        if node.source == RuleSetSource::Builtin {
            notices.push(
                div()
                    .ramp(ui, Ramp::Caption)
                    .text_color(ui.palette.text_secondary)
                    .child(self.formatter.text(Msg::RulesDetailBuiltinReadonly))
                    .into_any_element(),
            );
        }

        if node.enablement == NodeEnablement::DisabledByParent {
            notices.push(
                div()
                    .ramp(ui, Ramp::Caption)
                    .text_color(ui.palette.text_secondary)
                    .child(self.formatter.text(Msg::RulesDetailDisabledByParent))
                    .into_any_element(),
            );
        }

        if node.source == RuleSetSource::User && !node.children.is_empty() {
            notices.push(
                div()
                    .ramp(ui, Ramp::Caption)
                    .text_color(ui.palette.text_secondary)
                    .child(self.formatter.text(Msg::RulesActionDeleteHasChildren))
                    .into_any_element(),
            );
        }

        notices
    }

    fn render_detail_entries(
        &self,
        ui: &Widgets<'_>,
        node: &RuleTreeNode,
        detail: &RuleSetDetail,
        cx: &Context<Self>,
    ) -> Div {
        let space = &ui.metrics.space;
        let mut container = ui.card().flex().flex_col().gap(space.xs).p(space.xs).child(
            div()
                .px(space.m)
                .py(space.s)
                .ramp(ui, Ramp::BodyStrong)
                .text_color(ui.palette.text_primary)
                .child(self.formatter.text(Msg::RulesDetailEntriesHeading)),
        );

        container = container.child(
            div()
                .px(space.m)
                .ramp(ui, Ramp::Caption)
                .text_color(ui.palette.text_secondary)
                .child(self.formatter.text(Msg::RulesEntriesHelp)),
        );
        if detail.truncated {
            container = container.child(super::rules::render_truncated_notice(
                self.formatter,
                ui,
                Msg::RulesDetailTruncated,
                detail.entries.len(),
            ));
        }

        if detail.entries.is_empty() {
            return container.child(
                div()
                    .py(space.m)
                    .ramp(ui, Ramp::Body)
                    .text_color(ui.palette.text_secondary)
                    .child(self.formatter.text(Msg::RulesDetailEmpty)),
            );
        }

        container.children(
            detail
                .entries
                .iter()
                .enumerate()
                .map(|(index, entry)| self.render_entry_row(ui, node, index, entry, cx)),
        )
    }

    fn render_entry_row(
        &self,
        ui: &Widgets<'_>,
        node: &RuleTreeNode,
        index: usize,
        entry: &RuleEntryDetail,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        let space = &ui.metrics.space;
        let palette = ui.palette;
        let inactive = !matches!(entry.state, RuleEntryState::Effective);
        let label_color = if inactive {
            palette.text_secondary
        } else {
            palette.text_primary
        };

        let (kind_msg, _kind_tone) = match entry.entry_kind {
            RuleEntryKind::Rule => (Msg::RulesEntryKindRule, BadgeTone::Neutral),
            RuleEntryKind::Override => (Msg::RulesEntryKindOverride, BadgeTone::Caution),
            RuleEntryKind::Disable => (Msg::RulesEntryKindDisable, BadgeTone::Neutral),
        };
        let (state_msg, _state_tone) = match entry.state {
            RuleEntryState::Effective => (Msg::RulesEntryStateEffective, BadgeTone::Accent),
            RuleEntryState::Disabled => (Msg::RulesEntryStateDisabled, BadgeTone::Neutral),
            RuleEntryState::Overridden => (Msg::RulesEntryStateOverridden, BadgeTone::Caution),
            RuleEntryState::TargetMissing => {
                (Msg::RulesEntryStateTargetMissing, BadgeTone::Critical)
            }
        };

        let category_chip = entry.category.as_ref().map(|uuid| {
            if matches!(
                self.categories.read(cx).model().categories_state(),
                LoadState::Loading
            ) {
                return ui
                    .skeleton_block(SkeletonTone::Subtle)
                    .w(px(SKELETON_CHIP_WIDTH))
                    .h(px(SKELETON_CHIP_HEIGHT))
                    .rounded(ui.metrics.radius.control)
                    .into_any_element();
            }
            match self
                .categories
                .read(cx)
                .model()
                .resolve_entry_category(uuid)
            {
                ResolvedCategory::Active { name, color } => div()
                    .flex_shrink_0()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(space.xs)
                    .px(px(BADGE_PADDING_X))
                    .py(px(BADGE_PADDING_Y))
                    .rounded(ui.metrics.radius.control)
                    .bg(palette.fill_subtle_hover)
                    .when(palette.contrast == ContrastMode::High, |chip| {
                        chip.border_1().border_color(palette.stroke_card)
                    })
                    .child(ui.category_mark(ui.swatch(palette.category(color)), color))
                    .child(
                        div()
                            .ramp(ui, Ramp::Caption)
                            .text_color(palette.text_primary)
                            .child(self.formatter.category_name(&name)),
                    )
                    .into_any_element(),
                ResolvedCategory::Missing => {
                    let fg = if palette.contrast == ContrastMode::High {
                        palette.text_on_accent
                    } else {
                        palette.status_caution
                    };
                    div()
                        .flex_shrink_0()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(space.xxs)
                        .px(px(BADGE_PADDING_X))
                        .py(px(BADGE_PADDING_Y))
                        .rounded(ui.metrics.radius.control)
                        .bg(palette.status_caution_bg)
                        .when(palette.contrast == ContrastMode::High, |chip| {
                            chip.border_1().border_color(palette.stroke_card)
                        })
                        .child(ui.icon(IconName::TriangleAlert, Density::Compact, fg))
                        .child(
                            div()
                                .ramp(ui, Ramp::Caption)
                                .text_color(fg)
                                .child(self.formatter.text(Msg::RulesEntryCategoryMissing)),
                        )
                        .into_any_element()
                }
            }
        });

        let override_child_btn = (node.source == RuleSetSource::Builtin
            && entry.entry_kind == RuleEntryKind::Rule)
            .then(|| entry.qualified_target(&node.key))
            .flatten()
            .map(|target| {
                let parent_key = node.key.clone();
                let kind = node.kind;
                let rule_id = entry.rule_id.clone().unwrap_or_else(|| target.clone());
                ui.button(
                    ("rules-override-child", index),
                    Density::Compact,
                    ButtonContent::Label(self.formatter.text(Msg::RulesActionOverrideInChild)),
                )
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.open_override_child_rule_set(
                        parent_key.clone(),
                        kind,
                        rule_id.clone(),
                        target.clone(),
                        cx,
                    );
                }))
            });

        let status_text = if entry.state == RuleEntryState::TargetMissing {
            self.formatter.text(state_msg)
        } else if entry.entry_kind == RuleEntryKind::Disable {
            self.formatter.text(Msg::RulesDisabledByThisSet)
        } else if entry.entry_kind == RuleEntryKind::Override {
            entry
                .target
                .as_deref()
                .map(|target| {
                    self.formatter.text_with(
                        Msg::RulesOverrideTarget,
                        &[Arg::Name.with(&self.formatter.rule_target_name(target))],
                    )
                })
                .unwrap_or_else(|| self.formatter.text(kind_msg))
        } else {
            self.formatter.text(kind_msg)
        };
        let status = ui.chip(
            if inactive {
                ChipTone::Muted
            } else if entry.entry_kind == RuleEntryKind::Rule {
                ChipTone::Accent
            } else {
                ChipTone::Neutral
            },
            status_text,
        );
        let source = entry
            .provenance
            .last()
            .map_or(node.key.as_str(), |source| source.key.as_str());
        let priority = entry
            .priority
            .map(|priority| {
                self.formatter.text_with(
                    Msg::RulesEntryPriority,
                    &[Arg::Priority.with(&priority.to_string())],
                )
            })
            .unwrap_or_default();
        div()
            .id(("rules-entry", index))
            .flex()
            .flex_wrap()
            .items_start()
            .gap(space.s)
            .px(space.m)
            .py(px(10.))
            .hover(ui.subtle_hover())
            .when(inactive, |row| row.opacity(0.7))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(space.xs)
                    .flex_1()
                    .min_w(px(180.))
                    .child(
                        div()
                            .flex()
                            .flex_wrap()
                            .items_center()
                            .gap(space.s)
                            .child(
                                div()
                                    .ramp(ui, Ramp::BodyStrong)
                                    .text_color(label_color)
                                    .child(self.formatter.rule_entry_label(&entry.label)),
                            )
                            .child(status),
                    )
                    .child(self.render_readable_conditions(ui, index, &entry.summary, cx))
                    .children(override_child_btn),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .items_end()
                    .gap(space.xs)
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(space.s)
                            .child(
                                div()
                                    .ramp(ui, Ramp::Caption)
                                    .text_color(palette.text_tertiary)
                                    .child("→"),
                            )
                            .children(category_chip),
                    )
                    .child(
                        div()
                            .ramp(ui, Ramp::Caption)
                            .font(ui.mono_font())
                            .text_color(palette.text_secondary)
                            .child(format!("{priority} · {source}")),
                    ),
            )
    }

    fn render_readable_conditions(
        &self,
        ui: &Widgets<'_>,
        entry_index: usize,
        summary: &crate::model::rules::EntryConditionSummary,
        cx: &Context<Self>,
    ) -> Div {
        use crate::model::rules::EntryConditionSummary;
        let EntryConditionSummary::Conditions {
            combinator,
            items,
            privacy: None,
        } = summary
        else {
            return div().ramp(ui, Ramp::Body).child(
                self.formatter.entry_condition_summary(
                    summary,
                    self.categories.read(cx).model().categories(),
                ),
            );
        };
        if let Some(first) = items.first()
            && *combinator == quartz_protocol::rules::RuleMatch::Any
            && items.len() > 1
            && matches!(
                first.op,
                quartz_protocol::RuleOperator::Equals | quartz_protocol::RuleOperator::DomainSuffix
            )
            && items.iter().all(|item| {
                item.field == first.field
                    && item.op == first.op
                    && item.polarity == crate::model::rules::ConditionPolarity::Positive
            })
        {
            let (field, raw, operator) = self.formatter.readable_rule_condition(first);
            let operator = if first.op == quartz_protocol::RuleOperator::DomainSuffix {
                operator
            } else {
                self.formatter.text(Msg::RulesOpIn)
            };
            let value = format!(
                "[{}]",
                items
                    .iter()
                    .map(|item| item.value.as_str())
                    .collect::<Vec<_>>()
                    .join(", ")
            );
            return div()
                .flex()
                .items_center()
                .gap(ui.metrics.space.s)
                .child(
                    div()
                        .ramp(ui, Ramp::Caption)
                        .text_color(ui.palette.text_tertiary)
                        .child(self.formatter.text(Msg::RulesMatchAll)),
                )
                .child(
                    div()
                        .id(format!("rule-list-field-{entry_index}"))
                        .ramp(ui, Ramp::Body)
                        .border_b_1()
                        .border_color(ui.palette.text_tertiary)
                        .tooltip(move |_, cx| {
                            cx.new(|_| gpui_kit::component::tooltip::Tooltip::new(raw.clone()))
                                .into()
                        })
                        .child(field),
                )
                .child(
                    div()
                        .ramp(ui, Ramp::Body)
                        .text_color(ui.palette.text_secondary)
                        .child(operator),
                )
                .child(
                    div()
                        .ramp(ui, Ramp::Caption)
                        .font(ui.mono_font())
                        .whitespace_nowrap()
                        .child(value),
                );
        }
        div()
            .flex()
            .items_start()
            .gap(ui.metrics.space.s)
            .child(
                div()
                    .ramp(ui, Ramp::Caption)
                    .text_color(ui.palette.text_tertiary)
                    .child(self.formatter.text(
                        if *combinator == quartz_protocol::rules::RuleMatch::All {
                            Msg::RulesMatchAll
                        } else {
                            Msg::RulesMatchAny
                        },
                    )),
            )
            .child(div().flex().flex_col().gap(ui.metrics.space.xxs).children(
                items.iter().enumerate().map(|(index, condition)| {
                    let (field, raw, operator) = self.formatter.readable_rule_condition(condition);
                    div()
                        .flex()
                        .flex_wrap()
                        .items_center()
                        .gap(ui.metrics.space.xs)
                        .ramp(ui, Ramp::Body)
                        .child(
                            div()
                                .id(format!("rule-field-{entry_index}-{index}"))
                                .border_b_1()
                                .border_color(ui.palette.text_tertiary)
                                .tooltip(move |_, cx| {
                                    cx.new(|_| {
                                        gpui_kit::component::tooltip::Tooltip::new(raw.clone())
                                    })
                                    .into()
                                })
                                .child(field),
                        )
                        .child(div().text_color(ui.palette.text_secondary).child(operator))
                        .child(
                            div()
                                .ramp(ui, Ramp::Caption)
                                .font(ui.mono_font())
                                .px(ui.metrics.space.xs)
                                .rounded(ui.metrics.radius.control)
                                .bg(ui.palette.fill_subtle_hover)
                                .child(condition.value.clone()),
                        )
                }),
            ))
    }

    /// Page structure from `docs/design/redesign/src/quartz/shell.tsx::MasterDetailPage`.
    pub(super) fn render_rules_error_block<L>(
        &self,
        ui: &Widgets<'_>,
        title: Msg,
        message: Msg,
        error: &LoadDataError,
        retry_id: &'static str,
        on_retry: L,
    ) -> Div
    where
        L: Fn(&gpui_kit::ClickEvent, &mut gpui_kit::Window, &mut gpui_kit::App) + 'static,
    {
        let title_text = if title == Msg::RulesDetailFailedTitle {
            let name = self
                .state
                .rules
                .selected_node()
                .map(|node| self.formatter.rule_set_name(&node.key, &node.name))
                .unwrap_or_default();
            self.formatter.text_with(title, &[Arg::Name.with(&name)])
        } else {
            self.formatter.text(title)
        };
        ui.info_bar(
            InfoBarOptions {
                style: InfoBarStyle::Critical,
                title: Some(&title_text),
                body: &self.formatter.text(message),
                code: Some(&error.code().to_string()),
                page: title == Msg::RulesLoadFailedTitle,
            },
            Some(
                div()
                    .child(
                        ui.button(
                            retry_id,
                            Density::Compact,
                            ButtonContent::Label(self.formatter.text(Msg::RetryDay)),
                        )
                        .on_click(on_retry),
                    )
                    .into_any_element(),
            ),
            None,
        )
    }

    fn render_rules_stale_block(
        &self,
        ui: &Widgets<'_>,
        button_id: &'static str,
        cx: &Context<Self>,
    ) -> Div {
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
                            .child(self.formatter.text(Msg::RulesStaleTitle)),
                    ),
            )
            .child(
                div()
                    .ramp(ui, Ramp::Body)
                    .text_color(ui.palette.text_secondary)
                    .child(self.formatter.text(Msg::RulesStaleMessage)),
            )
            .child(
                div().child(
                    ui.button(
                        button_id,
                        Density::Compact,
                        ButtonContent::Label(self.formatter.text(Msg::RulesActionReload)),
                    )
                    .on_click(cx.listener(|this, _, _, cx| this.reload_rules_tree(cx))),
                ),
            )
    }
}

const fn rule_kind_msg(kind: RuleKind) -> Msg {
    match kind {
        RuleKind::Classification => Msg::RulesKindClassification,
        RuleKind::Extraction => Msg::RulesKindExtraction,
        RuleKind::Privacy => Msg::RulesKindPrivacy,
        RuleKind::PolicyCheck => Msg::PolicyRuleKind,
    }
}

pub(super) fn render_truncated_notice(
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

pub(super) fn badge(ui: &Widgets<'_>, text: String, tone: BadgeTone) -> Div {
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
