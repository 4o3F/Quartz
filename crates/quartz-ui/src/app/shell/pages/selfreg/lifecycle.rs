//! SelfReg shell signals, navigation guards and shell-level Escape priority.
use super::SelfRegScreen;
use crate::app::shell::coordination::{ShellSignal, ShellSignalOutcome};
use gpui_kit::Context;

use crate::app::shell::{
    Page,
    page_lifecycle::{LeaveDecision, LeaveOutcome},
};

impl SelfRegScreen {
    pub(in crate::app::shell) fn on_shell_signal(
        &mut self,
        signal: &ShellSignal<'_>,
        cx: &mut Context<Self>,
    ) -> ShellSignalOutcome {
        match signal {
            ShellSignal::SelfregSnapshot(snapshot) => {
                self.apply_snapshot((*snapshot).clone());
                cx.notify();
            }
            ShellSignal::SelfregChanged => {
                if self.reconcile_enabled_state(cx) {
                    return ShellSignalOutcome::SelfregInstanceChanged;
                }
            }
            ShellSignal::SelfregConflict => {
                self.version_conflict();
                cx.notify();
            }
            ShellSignal::SelfregRefreshed => {
                self.finish_review_target();
                self.refresh_snapshot(cx);
                cx.notify();
            }
            ShellSignal::Hiding => {
                self.close_policy_state();
                cx.notify();
            }
            ShellSignal::Shown => {
                self.open_selfreg_page(cx);
                cx.notify();
            }
            _ => {}
        }
        ShellSignalOutcome::None
    }
}

/// A busy self-regulation write blocks navigation; a dirty form blocks leaving its page.
pub(super) fn leave_outcome(
    page: &crate::model::selfreg::chains::SelfRegPage,
    dirty: bool,
    target: Page,
    decision: LeaveDecision,
) -> LeaveOutcome {
    if page.busy() || (target != Page::SelfReg && dirty && decision == LeaveDecision::Check) {
        LeaveOutcome::BlockAndPrompt
    } else {
        LeaveOutcome::Allow
    }
}

pub(super) fn panel_can_close(
    page: &crate::model::selfreg::chains::SelfRegPage,
    panel: Option<crate::app::shell::side_panel::SidePanel>,
) -> bool {
    use crate::app::shell::side_panel::SidePanel;
    !page.busy()
        || !matches!(
            panel,
            Some(SidePanel::SelfregForm | SidePanel::Adjudication | SidePanel::PolicySettle)
        )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::shell::side_panel::SidePanel;
    use crate::model::selfreg::chains::SelfRegPage;

    #[test]
    fn dirty_forms_block_leaving_and_busy_writes_also_block_reselecting() {
        let mut page = SelfRegPage::default();
        assert_eq!(
            leave_outcome(&page, false, Page::Today, LeaveDecision::Check),
            LeaveOutcome::Allow
        );
        assert_eq!(
            leave_outcome(&page, true, Page::Settings, LeaveDecision::Check),
            LeaveOutcome::BlockAndPrompt
        );
        assert_eq!(
            leave_outcome(&page, true, Page::SelfReg, LeaveDecision::Check),
            LeaveOutcome::Allow
        );
        assert_eq!(
            leave_outcome(&page, true, Page::Rules, LeaveDecision::RetainDraft),
            LeaveOutcome::Allow
        );
        page.set_busy(true);
        assert_eq!(
            leave_outcome(&page, true, Page::Rules, LeaveDecision::RetainDraft),
            LeaveOutcome::BlockAndPrompt
        );
        for target in [
            Page::Today,
            Page::Week,
            Page::Rules,
            Page::SelfReg,
            Page::Settings,
        ] {
            assert_eq!(
                leave_outcome(&page, false, target, LeaveDecision::Check),
                LeaveOutcome::BlockAndPrompt
            );
            assert_eq!(
                leave_outcome(&page, true, target, LeaveDecision::Check),
                LeaveOutcome::BlockAndPrompt
            );
        }
    }

    #[test]
    fn busy_selfreg_panels_cannot_close_or_be_replaced() {
        let mut page = SelfRegPage::default();
        for panel in [
            SidePanel::SelfregForm,
            SidePanel::Adjudication,
            SidePanel::PolicySettle,
        ] {
            assert!(panel_can_close(&page, Some(panel)));
            page.set_busy(true);
            assert!(!panel_can_close(&page, Some(panel)));
            page.set_busy(false);
        }
        page.set_busy(true);
        assert!(panel_can_close(&page, None));
        assert!(panel_can_close(&page, Some(SidePanel::Details)));
    }
}
