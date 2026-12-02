//! State owned by the Rules page, including its input entities and pending tasks.

use std::collections::BTreeSet;

use gpui_kit::{
    Entity, Hsla, Task,
    base::input::{GutterDecorationCollection, RangeDecorationCollection},
    component::input::{EditorState, InputState},
};
use quartz_protocol::{
    Uuid,
    query::UnclassifiedGroupBy,
    rules::{RuleDiagnostic, RuleKind},
    topic::LocalDate,
};

use super::{Page, rules::RulesMenu, synced_input::SyncedInput};
use crate::model::{
    ClassificationRulePrefill, FlatTreeRow, LeaveDecision, LeaveTarget, MutationActivity,
    RuleEditor, RuleEditorEffect, RuleImport, RuleTree, RulesEffect, RulesKeyAction, RulesPage,
    RulesTab, TreeDirection, UnclassifiedEffect, UnclassifiedQueue,
};

/// Rules page state stored directly in the application shell.
#[derive(Debug)]
pub(super) struct RulesScreen {
    pub(super) rules_compact_detail: bool,
    pub(super) rules_collapsed: BTreeSet<String>,
    pub(super) rules_menu: Option<RulesMenu>,
    pub(super) category_drag_gap: Option<(Uuid, bool)>,
    pub(super) rules: RulesPage,
    pub(super) category_name_input: Option<Entity<InputState>>,
    pub(super) category_name_focused: bool,
    pub(super) rule_editor: RuleEditor,
    pub(super) rule_editor_key_input: SyncedInput<Option<Entity<InputState>>>,
    pub(super) rule_editor_text_input: SyncedInput<Option<Entity<EditorState>>>,
    pub(super) rule_editor_diagnostics: Vec<RuleDiagnostic>,
    pub(super) rule_editor_diagnostic_palette: Option<(Hsla, Hsla)>,
    pub(super) rule_editor_gutter: Option<GutterDecorationCollection>,
    pub(super) rule_editor_error_background: Option<RangeDecorationCollection>,
    pub(super) rule_editor_validate_task: Option<Task<()>>,
    pub(super) rule_import: RuleImport,
    pub(super) rule_import_text_input: SyncedInput<Option<Entity<EditorState>>>,
    pub(super) rule_import_validate_task: Option<Task<()>>,
    pub(super) unclassified: UnclassifiedQueue,
    pub(super) unclassified_search_input: SyncedInput<Option<Entity<InputState>>>,
    pub(super) unclassified_query_task: Option<Task<()>>,
    pub(super) pending_leave_page: Option<Page>,
}

impl RulesScreen {
    pub(super) fn new() -> Self {
        Self {
            rules_compact_detail: false,
            rules_collapsed: Default::default(),
            rules_menu: None,
            category_drag_gap: None,
            rules: RulesPage::new(),
            category_name_input: None,
            category_name_focused: false,
            rule_editor: RuleEditor::new(),
            rule_editor_key_input: Default::default(),
            rule_editor_text_input: Default::default(),
            rule_editor_diagnostics: Vec::new(),
            rule_editor_diagnostic_palette: None,
            rule_editor_gutter: None,
            rule_editor_error_background: None,
            rule_editor_validate_task: None,
            rule_import: RuleImport::new(),
            rule_import_text_input: Default::default(),
            rule_import_validate_task: None,
            unclassified: UnclassifiedQueue::new(),
            unclassified_search_input: Default::default(),
            unclassified_query_task: None,
            pending_leave_page: None,
        }
    }

    pub(super) fn open_edit_rule_set(
        &mut self,
        key: String,
        kind: RuleKind,
        base_version: u32,
    ) -> RuleEditorEffect {
        self.close_rule_import_silently();
        self.rule_editor_validate_task = None;
        self.pending_leave_page = None;
        let effect = self.rule_editor.open_edit(key, kind, base_version);
        self.rule_editor_text_input.mark_dirty();
        effect
    }

    pub(super) fn open_override_child_rule_set(
        &mut self,
        parent: String,
        kind: RuleKind,
        rule_id: String,
        target: String,
    ) -> RuleEditorEffect {
        self.close_rule_import_silently();
        self.rule_editor_validate_task = None;
        self.pending_leave_page = None;
        let effect =
            self.rule_editor
                .open_override_child(parent, kind, &rule_id, target, self.rules.tree());
        self.rule_editor_key_input.mark_dirty();
        self.rule_editor_text_input.mark_dirty();
        effect
    }

    pub(super) fn open_prefilled_classification_rule_set(
        &mut self,
        prefill: ClassificationRulePrefill,
    ) -> RuleEditorEffect {
        self.close_rule_import_silently();
        self.rule_editor_validate_task = None;
        self.pending_leave_page = None;
        self.rules.set_active_tab(RulesTab::RuleSets);
        let effect = self
            .rule_editor
            .open_prefilled_classification(prefill, self.rules.tree());
        self.rule_editor_key_input.mark_dirty();
        self.rule_editor_text_input.mark_dirty();
        effect
    }

    pub(super) fn set_rule_editor_kind(&mut self, kind: RuleKind) -> RuleEditorEffect {
        let before_text = self
            .rule_editor
            .session()
            .map(|session| session.text().to_owned());
        let effect = self.rule_editor.set_new_kind(kind, self.rules.tree());
        let after_text = self
            .rule_editor
            .session()
            .map(|session| session.text().to_owned());
        if before_text != after_text {
            self.rule_editor_text_input.mark_dirty();
        }
        effect
    }

    pub(super) fn set_rule_editor_parent(&mut self, parent: Option<String>) -> RuleEditorEffect {
        let before_text = self
            .rule_editor
            .session()
            .map(|session| session.text().to_owned());
        let effect = self.rule_editor.set_new_parent(parent, self.rules.tree());
        let after_text = self
            .rule_editor
            .session()
            .map(|session| session.text().to_owned());
        if before_text != after_text {
            self.rule_editor_text_input.mark_dirty();
        }
        effect
    }

    pub(super) fn open_new_rule_set(&mut self) {
        self.close_rule_import_silently();
        self.rule_editor_validate_task = None;
        self.pending_leave_page = None;
        let default_kind = self
            .rules
            .selected_node()
            .map_or(RuleKind::Classification, |node| node.kind);
        self.rule_editor.open_new(default_kind, self.rules.tree());
        self.rule_editor_key_input.mark_dirty();
        self.rule_editor_text_input.mark_dirty();
    }

    pub(super) fn open_privacy_rule(
        &mut self,
        condition: crate::model::rule_editor::PrefilledCondition,
        comment: &str,
    ) -> RuleEditorEffect {
        self.close_rule_import_silently();
        self.rule_editor_validate_task = None;
        self.pending_leave_page = None;
        self.rules.set_active_tab(RulesTab::RuleSets);
        let effect = self
            .rule_editor
            .open_prefilled_privacy(condition, comment, self.rules.tree());
        self.rule_editor_key_input.mark_dirty();
        self.rule_editor_text_input.mark_dirty();
        effect
    }

    pub(super) fn cancel_leave_rule_editor(&mut self) {
        self.pending_leave_page = None;
        self.rule_editor.cancel_leave();
    }

    pub(super) fn confirm_leave_rule_editor(&mut self) -> Option<LeaveTarget> {
        let target = self.rule_editor.confirm_leave()?;
        self.rule_editor_validate_task = None;
        Some(target)
    }

    pub(super) fn request_leave_rule_editor(&mut self, target: LeaveTarget) -> LeaveDecision {
        let decision = self.rule_editor.request_leave(target);
        if matches!(decision, LeaveDecision::Proceed(_)) {
            self.rule_editor_validate_task = None;
            self.pending_leave_page = None;
        }
        decision
    }

    pub(super) fn open_rule_import_now(&mut self) {
        self.rule_import_validate_task = None;
        self.pending_leave_page = None;
        self.rule_import.open();
        self.rule_import_text_input.mark_dirty();
    }

    pub(super) fn close_rule_import_silently(&mut self) {
        if self
            .rule_import
            .session()
            .is_some_and(|session| session.importing == MutationActivity::Busy)
        {
            return;
        }
        self.rule_import_validate_task = None;
        self.rule_import.close();
    }

    pub(super) fn open_unclassified_tab(&mut self, today: LocalDate) -> UnclassifiedEffect {
        self.unclassified_query_task = None;
        self.unclassified_search_input.mark_dirty();
        self.unclassified.open(today)
    }

    pub(super) fn reload_unclassified(&mut self, today: LocalDate) -> UnclassifiedEffect {
        self.unclassified_query_task = None;
        self.unclassified.reload(today)
    }

    pub(super) fn set_unclassified_group_by(
        &mut self,
        group_by: UnclassifiedGroupBy,
        today: LocalDate,
    ) -> UnclassifiedEffect {
        self.unclassified_query_task = None;
        self.unclassified.set_group_by(group_by, today)
    }

    pub(super) fn visible_rule_rows<'a>(&self, tree: &'a RuleTree) -> Vec<FlatTreeRow<'a>> {
        let mut hidden_depth = None;
        tree.flatten()
            .into_iter()
            .filter(|row| {
                if hidden_depth.is_some_and(|depth| row.depth > depth) {
                    return false;
                }
                hidden_depth = self
                    .rules_collapsed
                    .contains(&row.node.key)
                    .then_some(row.depth);
                true
            })
            .collect()
    }

    pub(super) fn handle_rules_tree_key(&mut self, action: RulesKeyAction) -> RulesEffect {
        if matches!(action, RulesKeyAction::Open) {
            self.rules_compact_detail = true;
        }
        if let RulesKeyAction::Move(direction) = action {
            let key = self.rules.tree().and_then(|tree| {
                let rows = self.visible_rule_rows(tree);
                let current = rows
                    .iter()
                    .position(|row| Some(row.node.key.as_str()) == self.rules.selected_key());
                let index = match (current, direction) {
                    (None, _) => 0,
                    (Some(index), TreeDirection::Up) => index.saturating_sub(1),
                    (Some(index), TreeDirection::Down) => {
                        index.saturating_add(1).min(rows.len().saturating_sub(1))
                    }
                };
                rows.get(index).map(|row| row.node.key.clone())
            });
            key.map_or(RulesEffect::None, |key| self.rules.select(key))
        } else {
            self.rules.handle_key(action)
        }
    }
}
