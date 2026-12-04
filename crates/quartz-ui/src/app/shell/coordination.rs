//! Coordinates changes that affect more than one page.

use super::pages::{
    rules::host::RulesEvent, selfreg::host::SelfRegEvent, settings::host::SettingsEvent,
    today::host::TodayEvent,
};
use super::{AppShell, Page, side_panel::SidePanel};
use crate::{format::Formatter, link::Link, model::selfreg::adjudication::Target};
use gpui_kit::Context;
use quartz_schema::state::StateSnapshot;
use quartz_schema::{self as wire, topic::LocalDate};

impl AppShell {
    pub(crate) fn day_changed(&mut self, date: LocalDate, cx: &mut Context<Self>) {
        self.today_page()
            .update(cx, |page, cx| page.on_annotations_day_changed(date, cx));
        self.on_week_day_changed(date, cx);
        self.rules_page()
            .update(cx, |page, cx| page.on_day_changed(date, cx));
        if matches!(self.page(cx), Page::Today | Page::Week) {
            cx.notify();
        }
    }

    pub(crate) fn selfreg_changed(
        &mut self,
        snapshot: wire::selfreg::SelfregSnapshot,
        cx: &mut Context<Self>,
    ) {
        if self.selfreg_page().read(cx).ignores_snapshot(&snapshot) {
            return;
        }
        if self.selfreg_enabled(cx).is_some() {
            self.set_selfreg_enabled(Some(snapshot.enabled), cx);
        }
        self.settings_screen.update(cx, |page, cx| {
            page.observe_selfreg_snapshot(&snapshot);
            cx.notify();
        });
        if !snapshot.enabled && self.side_panel(cx) == Some(SidePanel::SignalSourceCreate) {
            self.set_side_panel(None, cx);
        }
        self.selfreg_page().update(cx, |page, cx| {
            page.apply_snapshot(snapshot);
            cx.notify();
        });
        self.on_selfreg_snapshot(cx);
        cx.notify();
    }

    pub(crate) fn selfreg_conflict(&mut self, cx: &mut Context<Self>) {
        if self.page(cx) == Page::SelfReg {
            self.selfreg_page().update(cx, |page, cx| {
                page.version_conflict();
                cx.notify();
            });
        }
        self.load_selfreg_data(cx);
        if self.page(cx) == Page::SelfReg {
            self.open_selfreg_page(cx);
        }
        cx.notify();
    }

    pub(in crate::app::shell) fn on_rules_mutated(&mut self, cx: &mut Context<Self>) {
        self.refresh_shell_context(cx);
        self.rules_page()
            .update(cx, |page, cx| page.refresh_unclassified_after_rules(cx));
        self.on_week_rules_mutated(cx);
    }
    pub(crate) fn connect(&mut self, link: Link, snapshot: StateSnapshot, cx: &mut Context<Self>) {
        self.context.env.update(cx, |env, cx| {
            env.link = Some(link.clone());
            cx.notify();
        });
        self.update_snapshot(snapshot.clone(), cx);
        self.today_page()
            .update(cx, |page, cx| page.connect(link, snapshot, cx));
        self.refresh_shell_context(cx);
        self.settings_screen.update(cx, |page, cx| {
            page.connect(cx);
        });
        match self.page(cx) {
            Page::Rules => self.open_rules_page(cx),
            Page::Week => self.open_week_page(cx),
            Page::Settings => self
                .settings_screen
                .update(cx, |page, cx| page.activate(cx)),
            Page::Today | Page::SelfReg => {}
        }
        cx.notify();
    }

    pub(crate) fn state_changed(
        &mut self,
        snapshot: StateSnapshot,
        formatter: Formatter,
        cx: &mut Context<Self>,
    ) {
        self.set_formatter(formatter, cx);
        let previous_today = self.current_logical_today(cx);
        let new_today = snapshot.logical_date;
        self.settings_screen.update(cx, |page, cx| {
            page.observe_recording_snapshot(&snapshot, previous_today != new_today, cx);
        });
        self.update_snapshot(snapshot.clone(), cx);
        self.today_page()
            .update(cx, |page, cx| page.state_changed(snapshot, cx));
        self.on_week_snapshot_changed(previous_today, cx);
        cx.notify();
    }

    pub(crate) fn prepare_hide(&mut self, cx: &mut Context<Self>) {
        self.close_policy_panel(cx);
        self.settings_screen.update(cx, |page, cx| {
            page.prepare_hide(cx);
        });
        self.rules_page().update(cx, |page, _| {
            page.prepare_hide();
        });
        self.today_page().update(cx, |page, _| page.prepare_hide());
        if matches!(
            self.side_panel(cx),
            Some(SidePanel::Details | SidePanel::SignalSourceCreate)
        ) {
            self.set_side_panel(None, cx);
        }
    }

    pub(crate) fn on_shown(&mut self, cx: &mut Context<Self>) {
        match self.page(cx) {
            Page::Today => self.today_page().update(cx, |page, cx| page.on_shown(cx)),
            Page::Week => self.open_week_page(cx),
            Page::Rules => self.open_rules_page(cx),
            Page::SelfReg => self.open_selfreg_page(cx),
            Page::Settings => self
                .settings_screen
                .update(cx, |page, cx| page.activate(cx)),
        }
        cx.notify();
    }

    pub(in crate::app::shell) fn on_selfreg_snapshot(&mut self, cx: &mut Context<Self>) {
        self.refresh_shell_context(cx);
        let changed = self
            .selfreg_page()
            .update(cx, |page, cx| page.reconcile_enabled_state(cx));
        if changed {
            self.settings_screen
                .update(cx, |page, cx| page.reset_selfreg_instance(cx));
            if matches!(
                self.side_panel(cx),
                Some(SidePanel::Adjudication | SidePanel::PolicySettle)
            ) {
                self.set_side_panel(None, cx);
            }
        }
        if !self.selfreg_visible(cx) {
            if matches!(
                self.side_panel(cx),
                Some(
                    SidePanel::SignalSourceCreate
                        | SidePanel::SelfregForm
                        | SidePanel::Adjudication
                        | SidePanel::PolicySettle
                )
            ) {
                self.set_side_panel(None, cx);
            }
            if self.page(cx) == Page::SelfReg {
                self.change_page(Page::Today, cx);
            }
            return;
        }
        let source_version = self.settings_screen.read(cx).source_version();
        if changed
            || (self.page(cx) == Page::Settings
                && self
                    .selfreg_page()
                    .read(cx)
                    .needs_source_refresh(source_version))
        {
            self.load_selfreg_data(cx);
        }
        self.selfreg_page().update(cx, |page, cx| {
            page.finish_review_target();
            page.refresh_snapshot(cx);
            cx.notify();
        });
    }

    pub(super) fn open_adjudication(&mut self, target: Target, cx: &mut Context<Self>) {
        if self.live_link(cx).is_none() || !self.selfreg_page().read(cx).can_begin_adjudication() {
            return;
        }
        if !self.open_side_panel(SidePanel::Adjudication, cx) {
            return;
        }
        self.change_page(Page::SelfReg, cx);
        self.cancel_details(cx);
        self.today_page()
            .update(cx, |page, cx| page.close_annotation_draft(cx));
        self.refresh_shell_context(cx);
        self.selfreg_page()
            .update(cx, |page, cx| page.begin_adjudication(target, cx));
    }

    pub(super) fn handle_today_event(&mut self, event: &TodayEvent, cx: &mut Context<Self>) {
        match event {
            TodayEvent::OpenPanel(action) => {
                let panel = action.panel();
                if self.accept_side_panel_change(Some(panel), cx) {
                    self.set_side_panel(Some(panel), cx);
                    self.today_page()
                        .update(cx, |page, cx| page.apply_panel_action(action.clone(), cx));
                }
            }
            TodayEvent::Panel(Some(panel)) => {
                self.replace_side_panel(Some(*panel), cx);
            }
            TodayEvent::Panel(None) => {
                let had_details = self.today_page().read(cx).has_details();
                if matches!(
                    self.side_panel(cx),
                    Some(SidePanel::Details | SidePanel::Annotation)
                ) && self.accept_side_panel_change(None, cx)
                    && self.replace_side_panel(None, cx)
                    && had_details
                {
                    self.send_detail_intent(None, cx);
                }
            }
            TodayEvent::Navigate(page) => self.set_page(*page, cx),
            TodayEvent::OpenUnclassified => {
                self.set_page(Page::Rules, cx);
                self.rules_page().update(cx, |page, cx| {
                    page.show_unclassified(cx);
                });
            }
            TodayEvent::EnsureCategories => self.ensure_rules_categories(cx),
            TodayEvent::ReloadCategories => self.reload_rules_categories(cx),
            TodayEvent::RulesMutated => self.on_rules_mutated(cx),
            TodayEvent::Classification(prefill) => {
                self.open_prefilled_classification_rule_set(prefill.clone(), cx)
            }
            TodayEvent::Privacy(condition) => self.open_privacy_rule(condition.clone(), cx),
        }
        cx.notify();
    }

    pub(super) fn handle_settings_event(&mut self, event: &SettingsEvent, cx: &mut Context<Self>) {
        match event {
            SettingsEvent::Enabled(enabled) => {
                self.set_selfreg_enabled(Some(*enabled), cx);
                self.on_selfreg_snapshot(cx);
            }
            SettingsEvent::Chains(chains) => self.selfreg_page().update(cx, |page, cx| {
                page.apply_chains(chains.clone());
                cx.notify();
            }),
            SettingsEvent::SourcePanel(true) => {
                self.open_side_panel(SidePanel::SignalSourceCreate, cx);
            }
            SettingsEvent::SourcePanel(false) => {
                if self.side_panel(cx) != Some(SidePanel::SignalSourceCreate) {
                    return;
                }
                self.set_side_panel(None, cx);
            }
        }
        cx.notify();
    }

    pub(super) fn handle_selfreg_event(&mut self, event: &SelfRegEvent, cx: &mut Context<Self>) {
        match event {
            SelfRegEvent::Panel(panel) => {
                // The page has already run the previous SelfReg panel's cancel path.
                if let Some(panel) = panel {
                    self.replace_side_panel(Some(*panel), cx);
                } else if matches!(
                    self.side_panel(cx),
                    Some(
                        SidePanel::SelfregForm | SidePanel::Adjudication | SidePanel::PolicySettle
                    )
                ) {
                    self.set_side_panel(None, cx);
                }
            }
            SelfRegEvent::Navigate(page) => self.set_page(*page, cx),
            SelfRegEvent::Review(target) => self.open_adjudication(target.clone(), cx),
            SelfRegEvent::CreateRule => {
                self.set_page_with(
                    Page::Rules,
                    crate::app::shell::page_lifecycle::LeaveDecision::RetainDraft,
                    cx,
                );
                if self.page(cx) == Page::Rules {
                    self.rules_page().update(cx, |page, cx| {
                        page.open_new_rule_set(cx);
                        page.set_rule_editor_kind(wire::rules::AuthoredRuleKind::PolicyCheck, cx);
                    });
                }
            }
        }
        cx.notify();
    }

    pub(super) fn handle_rules_event(&mut self, event: &RulesEvent, cx: &mut Context<Self>) {
        match event {
            RulesEvent::CategoryPanel(true) => {
                self.open_side_panel(SidePanel::CategoryEditor, cx);
            }
            RulesEvent::CategoryPanel(false) => {
                if self.side_panel(cx) == Some(SidePanel::CategoryEditor) {
                    self.set_side_panel(None, cx);
                }
            }
            RulesEvent::Mutated => self.on_week_rules_mutated(cx),
            RulesEvent::LeavePage(page) => self.set_page(*page, cx),
        }
        cx.notify();
    }
}
