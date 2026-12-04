//! State owned by the Rules page, including its input entities and pending tasks.

use std::collections::BTreeSet;

use gpui_kit::{
    Entity, Hsla, Task,
    base::input::{GutterDecorationCollection, RangeDecorationCollection},
    component::input::{EditorState, InputState},
};
use quartz_protocol::{
    query::UnclassifiedGroupBy,
    rules::{RuleDiagnostic, RuleKind},
    topic::LocalDate,
};

use crate::{
    app::shell::{Page, pages::rules::view::RulesMenu, synced_input::SyncedInput},
    model::{
        ClassificationRulePrefill, FlatTreeRow, LeaveDecision, LeaveTarget, MutationActivity,
        RuleEditor, RuleEditorEffect, RuleImport, RuleTree, RulesEffect, RulesKeyAction, RulesPage,
        RulesTab, TreeDirection, UnclassifiedEffect, UnclassifiedQueue,
    },
};

/// Rules state and transitions, independent of the shell entity.
#[derive(Debug)]
pub(in crate::app::shell) struct RulesState {
    pub(super) rules_compact_detail: bool,
    pub(super) rules_collapsed: BTreeSet<String>,
    pub(super) rules_menu: Option<RulesMenu>,
    pub(super) rules: RulesPage,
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

impl RulesState {
    pub(in crate::app::shell) fn new() -> Self {
        Self {
            rules_compact_detail: false,
            rules_collapsed: Default::default(),
            rules_menu: None,
            rules: RulesPage::new(),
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

    pub(in crate::app::shell) fn open_edit_rule_set(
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

    pub(in crate::app::shell) fn open_override_child_rule_set(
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

    pub(in crate::app::shell) fn open_prefilled_classification_rule_set(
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

    pub(in crate::app::shell) fn set_rule_editor_kind(
        &mut self,
        kind: RuleKind,
    ) -> RuleEditorEffect {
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

    pub(in crate::app::shell) fn set_rule_editor_parent(
        &mut self,
        parent: Option<String>,
    ) -> RuleEditorEffect {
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

    pub(in crate::app::shell) fn open_new_rule_set(&mut self) {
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

    pub(in crate::app::shell) fn open_privacy_rule(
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

    pub(in crate::app::shell) fn cancel_leave_rule_editor(&mut self) {
        self.pending_leave_page = None;
        self.rule_editor.cancel_leave();
    }

    pub(in crate::app::shell) fn confirm_leave_rule_editor(&mut self) -> Option<LeaveTarget> {
        let target = self.rule_editor.confirm_leave()?;
        self.rule_editor_validate_task = None;
        Some(target)
    }

    pub(in crate::app::shell) fn request_leave_rule_editor(
        &mut self,
        target: LeaveTarget,
    ) -> LeaveDecision {
        let decision = self.rule_editor.request_leave(target);
        if matches!(decision, LeaveDecision::Proceed(_)) {
            self.rule_editor_validate_task = None;
            self.pending_leave_page = None;
        }
        decision
    }

    pub(in crate::app::shell) fn open_rule_import_now(&mut self) {
        self.rule_import_validate_task = None;
        self.pending_leave_page = None;
        self.rule_import.open();
        self.rule_import_text_input.mark_dirty();
    }

    pub(in crate::app::shell) fn close_rule_import_silently(&mut self) {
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

    pub(in crate::app::shell) fn open_unclassified_tab(
        &mut self,
        today: LocalDate,
    ) -> UnclassifiedEffect {
        self.unclassified_query_task = None;
        self.unclassified_search_input.mark_dirty();
        self.unclassified.open(today)
    }

    pub(in crate::app::shell) fn reload_unclassified(
        &mut self,
        today: LocalDate,
    ) -> UnclassifiedEffect {
        self.unclassified_query_task = None;
        self.unclassified.reload(today)
    }

    pub(in crate::app::shell) fn set_unclassified_group_by(
        &mut self,
        group_by: UnclassifiedGroupBy,
        today: LocalDate,
    ) -> UnclassifiedEffect {
        self.unclassified_query_task = None;
        self.unclassified.set_group_by(group_by, today)
    }

    pub(in crate::app::shell) fn visible_rule_rows<'a>(
        &self,
        tree: &'a RuleTree,
    ) -> Vec<FlatTreeRow<'a>> {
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

    pub(in crate::app::shell) fn handle_rules_tree_key(
        &mut self,
        action: RulesKeyAction,
    ) -> RulesEffect {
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

impl RulesState {
    pub(in crate::app::shell) fn leave_outcome(
        &self,
        target: Page,
    ) -> crate::app::shell::page_lifecycle::LeaveOutcome {
        use crate::app::shell::page_lifecycle::LeaveOutcome;
        if target == Page::Rules {
            return LeaveOutcome::Allow;
        }
        let editor_blocks = self.rule_editor.session().is_some_and(|session| {
            session.saving == MutationActivity::Busy
                || session.dirty == crate::model::rule_editor::DirtyState::Dirty
        });
        let import_blocks = self
            .rule_import
            .session()
            .is_some_and(|session| session.importing == MutationActivity::Busy);
        if editor_blocks || import_blocks {
            LeaveOutcome::BlockAndPrompt
        } else {
            LeaveOutcome::Allow
        }
    }

    /// Keeps the requested destination until the user resolves the editor's leave prompt.
    pub(in crate::app::shell) fn request_leave_page(&mut self, page: Page) -> bool {
        if self.rule_editor.is_open() {
            match self.rule_editor.request_leave(LeaveTarget::LeavePage) {
                LeaveDecision::Proceed(_) => {
                    self.rule_editor_validate_task = None;
                    self.pending_leave_page = None;
                }
                LeaveDecision::NeedsConfirm => {
                    self.pending_leave_page = Some(page);
                    return false;
                }
                LeaveDecision::Busy => return false,
            }
        }
        if self.rule_import.is_open() {
            if self
                .rule_import
                .session()
                .is_some_and(|session| session.importing == MutationActivity::Busy)
            {
                return false;
            }
            self.close_rule_import_silently();
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{LeaveConfirmation, RuleImportEffect};

    #[test]
    pub(super) fn dirty_editor_retains_destination_until_discard_is_confirmed() {
        let mut page = RulesState::new();
        page.open_new_rule_set();
        let _ = page.rule_editor.set_text("unsaved rules".to_owned());
        assert_eq!(
            page.leave_outcome(Page::Rules),
            crate::app::shell::page_lifecycle::LeaveOutcome::Allow
        );
        assert_eq!(
            page.leave_outcome(Page::Week),
            crate::app::shell::page_lifecycle::LeaveOutcome::BlockAndPrompt
        );
        assert_eq!(page.pending_leave_page, None);
        assert!(!page.request_leave_page(Page::Week));
        assert_eq!(page.pending_leave_page, Some(Page::Week));
        assert_eq!(
            page.rule_editor.session().expect("open editor").text(),
            "unsaved rules"
        );
        assert_eq!(
            page.confirm_leave_rule_editor(),
            Some(LeaveTarget::LeavePage)
        );
        assert_eq!(page.pending_leave_page.take(), Some(Page::Week));
        assert!(!page.rule_editor.is_open());
    }

    #[test]
    pub(super) fn confirmed_discard_allows_navigation_to_recheck_the_guard() {
        use crate::app::shell::page_lifecycle::LeaveOutcome;
        for target in [Page::Today, Page::Week, Page::SelfReg, Page::Settings] {
            let mut page = RulesState::new();
            page.open_new_rule_set();
            let _ = page.rule_editor.set_text("unsaved rules".to_owned());
            assert!(!page.request_leave_page(target));
            assert_eq!(
                page.confirm_leave_rule_editor(),
                Some(LeaveTarget::LeavePage)
            );
            let destination = page
                .pending_leave_page
                .take()
                .expect("confirmed destination");
            assert_eq!(destination, target);
            assert_eq!(page.leave_outcome(destination), LeaveOutcome::Allow);
            assert!(page.request_leave_page(destination));
            assert!(page.pending_leave_page.is_none());
        }
    }

    #[test]
    pub(super) fn cancelling_leave_preserves_text_and_clears_destination() {
        let mut page = RulesState::new();
        page.open_new_rule_set();
        let _ = page.rule_editor.set_text("unsaved rules".to_owned());
        assert!(!page.request_leave_page(Page::Settings));
        page.cancel_leave_rule_editor();
        assert_eq!(page.pending_leave_page, None);
        let session = page.rule_editor.session().expect("editor remains open");
        assert_eq!(session.text(), "unsaved rules");
        assert_eq!(session.leave_confirm, LeaveConfirmation::Idle);
    }

    #[test]
    pub(super) fn clean_editor_and_idle_import_close_when_leaving() {
        let mut page = RulesState::new();
        page.open_new_rule_set();
        assert!(page.rule_editor_key_input.is_dirty());
        assert!(page.rule_editor_text_input.is_dirty());
        assert_eq!(
            page.leave_outcome(Page::Today),
            crate::app::shell::page_lifecycle::LeaveOutcome::Allow
        );
        assert!(page.rule_editor.is_open());
        assert!(page.request_leave_page(Page::Today));
        assert!(!page.rule_editor.is_open());
        page.open_rule_import_now();
        assert!(page.rule_import_text_input.is_dirty());
        assert!(page.request_leave_page(Page::SelfReg));
        assert!(!page.rule_import.is_open());
    }

    #[test]
    pub(super) fn importing_blocks_navigation_and_retains_import_session() {
        let mut page = RulesState::new();
        page.open_rule_import_now();
        let RuleImportEffect::ScheduleValidate { generation } = page
            .rule_import
            .set_text("[set]\nkey = \"user.example\"\n".to_owned(), None)
        else {
            panic!("import schedules validation");
        };
        let RuleImportEffect::Validate { generation, .. } =
            page.rule_import.trigger_validate(generation)
        else {
            panic!("validation starts for the current buffer");
        };
        page.rule_import.apply_validation_finished(
            generation,
            Ok(quartz_protocol::rules::RulesTextValidateResponse {
                valid: true,
                diagnostics: Vec::new(),
                truncated: false,
            }),
        );
        assert!(matches!(
            page.rule_import.submit_import(None),
            RuleImportEffect::Import { .. }
        ));
        assert_eq!(
            page.leave_outcome(Page::Today),
            crate::app::shell::page_lifecycle::LeaveOutcome::BlockAndPrompt
        );
        assert!(!page.request_leave_page(Page::Today));
        assert!(page.rule_import.is_open());
        assert_eq!(
            page.rule_import
                .session()
                .expect("import session")
                .importing,
            MutationActivity::Busy
        );
    }

    #[test]
    pub(super) fn opening_an_editor_replaces_idle_import_and_marks_inputs_for_sync() {
        let mut page = RulesState::new();
        page.open_rule_import_now();
        page.pending_leave_page = Some(Page::Week);
        page.open_new_rule_set();
        assert!(!page.rule_import.is_open());
        assert_eq!(page.pending_leave_page, None);
        assert!(page.rule_editor_key_input.take_dirty());
        assert!(page.rule_editor_text_input.take_dirty());
        assert!(!page.rule_editor_key_input.take_dirty());
        assert!(!page.rule_editor_text_input.take_dirty());
    }
}
