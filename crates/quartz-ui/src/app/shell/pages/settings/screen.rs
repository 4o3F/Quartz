//! State owned by the Settings page, including its input entities and dialogs.

use crate::app::widgets::Widgets;
use gpui_kit::{
    Context, FocusHandle, InteractiveElement as _, IntoElement, ParentElement as _, Render,
    ScrollHandle, Styled as _, Window, div,
};
use quartz_protocol as wire;
use quartz_protocol::{settings::TitleRetention, topic::LocalDate};

use crate::{
    app::shell::{
        calendar::{self, CalendarMonth, MonthDirection},
        pages::settings::view::{
            DeleteDateField, SettingsCalendar, SettingsSelects, selfreg::SelfregInputs,
        },
        synced_input::SyncedInput,
    },
    model::{
        GeneralSettingChange, SettingsEffect, SettingsPage, max_deletable_date,
        selfreg::settings::SelfregSettingsCard,
    },
};

/// Immutable shared values supplied by the shell when they change.
#[derive(Debug)]
pub(in crate::app::shell) struct SettingsContext {
    pub(in crate::app::shell) formatter: crate::format::Formatter,
    pub(in crate::app::shell) tokens: std::rc::Rc<crate::app::tokens::Tokens>,
    pub(in crate::app::shell) text_scale: crate::text_scale::TextScale,
    pub(in crate::app::shell) today: LocalDate,
    pub(in crate::app::shell) first_weekday: Option<jiff::civil::Weekday>,
    pub(in crate::app::shell) hour_cycle: Option<quartz_protocol::state::HourCycle>,
    pub(in crate::app::shell) mode: gpui_kit::component::ThemeMode,
}

/// Settings page entity, including input subscriptions and local rendering.
#[derive(Debug)]
pub(crate) struct SettingsScreen<Focus = FocusHandle> {
    pub(super) tokens: std::rc::Rc<crate::app::tokens::Tokens>,
    pub(super) mode: gpui_kit::component::ThemeMode,
    pub(super) active: bool,
    pub(super) formatter: crate::format::Formatter,
    pub(super) text_scale: crate::text_scale::TextScale,
    pub(super) today: LocalDate,
    pub(super) first_weekday: Option<jiff::civil::Weekday>,
    pub(super) hour_cycle: Option<quartz_protocol::state::HourCycle>,
    pub(super) link: Option<crate::link::Link>,
    pub(super) focus: Focus,
    pub(super) panel_focus: Focus,
    pub(super) arrangement: crate::layout::ChartArrangement,
    pub(super) placement: crate::layout::PanelPlacement,
    pub(super) preview_scroll: Option<ScrollHandle>,
    #[cfg(feature = "preview")]
    pub(super) preview: bool,
    #[cfg(feature = "preview")]
    pub(super) preview_item_failed: bool,
    pub(super) settings_scroll: ScrollHandle,
    pub(super) settings_active_group: usize,
    pub(super) settings_scroll_target: Option<usize>,
    pub(super) settings_index_open: bool,
    pub(super) settings_backups_expanded: bool,
    pub(super) settings: SettingsPage,
    pub(super) selfreg_settings: SelfregSettingsCard,
    pub(super) selfreg_inputs: SelfregInputs,
    pub(super) settings_selects: SyncedInput<SettingsSelects>,
    pub(super) settings_calendar: Option<SettingsCalendar>,
}

impl SettingsScreen {
    pub(in crate::app::shell) fn sync_context(
        &mut self,
        frame: &crate::app::shell::page_lifecycle::PageFrame,
        cx: &mut gpui_kit::Context<Self>,
    ) {
        let active = frame.page == crate::app::shell::Page::Settings;

        let changed = !std::rc::Rc::ptr_eq(&self.tokens, &frame.tokens)
            || self.mode != frame.mode
            || self.active != active
            || self.formatter != frame.formatter
            || self.text_scale != frame.text_scale
            || self.today != frame.today
            || self.first_weekday != frame.first_weekday
            || self.hour_cycle != frame.hour_cycle
            || self.arrangement != frame.arrangement
            || self.placement != frame.placement;
        if self.formatter != frame.formatter {
            self.settings_selects.mark_dirty();
        }
        self.tokens = frame.tokens.clone();
        self.mode = frame.mode;
        self.active = active;
        self.formatter = frame.formatter;
        self.text_scale = frame.text_scale;
        self.today = frame.today;
        self.first_weekday = frame.first_weekday;
        self.hour_cycle = frame.hour_cycle;
        self.arrangement = frame.arrangement;
        self.placement = frame.placement;
        if changed {
            cx.notify();
        }
    }

    pub(in crate::app::shell) fn new(context: SettingsContext, cx: &mut Context<Self>) -> Self {
        Self::with_focus(context, cx.focus_handle(), cx.focus_handle())
    }
}

impl<Focus> SettingsScreen<Focus> {
    pub(super) fn with_focus(context: SettingsContext, focus: Focus, panel_focus: Focus) -> Self {
        let SettingsContext {
            formatter,
            tokens,
            text_scale,
            today,
            first_weekday,
            hour_cycle,
            mode,
        } = context;
        Self {
            tokens,
            mode,
            active: false,
            formatter,
            text_scale,
            today,
            first_weekday,
            hour_cycle,
            link: None,
            focus,
            panel_focus,
            arrangement: crate::layout::ChartArrangement::Stacked,
            placement: crate::layout::PanelPlacement::Closed,
            preview_scroll: None,
            #[cfg(feature = "preview")]
            preview: false,
            #[cfg(feature = "preview")]
            preview_item_failed: false,
            settings_scroll: ScrollHandle::new(),
            settings_active_group: 0,
            settings_scroll_target: None,
            settings_index_open: false,
            settings_backups_expanded: true,
            settings: SettingsPage::new(),
            selfreg_settings: Default::default(),
            selfreg_inputs: Default::default(),
            settings_selects: Default::default(),
            settings_calendar: None,
        }
    }

    pub(in crate::app::shell) fn reset_selfreg_instance_state(&mut self) {
        self.selfreg_settings.source_version = quartz_protocol::selfreg::SelfregVersion::default();
        self.selfreg_settings.conflicted = false;
    }
    pub(in crate::app::shell) fn reset_navigation_state(&mut self) {
        self.settings_calendar = None;
        self.settings_index_open = false;
        self.selfreg_settings.capture = None;
    }
    pub(in crate::app::shell) fn change_general_setting_state(
        &mut self,
        change: GeneralSettingChange,
    ) -> SettingsEffect {
        let effect = self.settings.change_general(change);
        self.settings_selects.mark_dirty();
        effect
    }

    pub(in crate::app::shell) fn select_title_retention_state(
        &mut self,
        target: TitleRetention,
    ) -> SettingsEffect {
        let effect = self.settings.select_title_retention(target);
        self.settings_selects.mark_dirty();
        effect
    }

    pub(in crate::app::shell) fn confirm_title_retention_state(&mut self) -> SettingsEffect {
        let effect = self.settings.confirm_title_retention();
        self.settings_selects.mark_dirty();
        effect
    }

    pub(in crate::app::shell) fn cancel_title_retention_state(&mut self) {
        self.settings.cancel_title_retention();
        self.settings_selects.mark_dirty();
    }

    /// Returns whether the caller should notify after changing the calendar.
    pub(in crate::app::shell) fn toggle_settings_calendar_state(
        &mut self,
        field: DeleteDateField,
        today: LocalDate,
    ) -> bool {
        if self.settings.data_operation().is_busy() {
            return false;
        }
        let Some(yesterday) = max_deletable_date(today) else {
            return false;
        };
        if self
            .settings_calendar
            .is_some_and(|open| open.field == field)
        {
            self.settings_calendar = None;
            return true;
        }
        let anchor = match field {
            DeleteDateField::Start => self
                .settings
                .delete_start()
                .or_else(|| self.settings.delete_end())
                .unwrap_or(yesterday),
            DeleteDateField::End => self
                .settings
                .delete_end()
                .or_else(|| self.settings.delete_start())
                .unwrap_or(yesterday),
        }
        .min(yesterday);
        self.settings_calendar = Some(SettingsCalendar {
            field,
            month: CalendarMonth::new(anchor),
        });
        true
    }

    /// Returns whether the caller should notify after changing the month.
    pub(in crate::app::shell) fn move_settings_calendar_state(
        &mut self,
        direction: MonthDirection,
        today: LocalDate,
    ) -> bool {
        let Some(open) = self.settings_calendar else {
            return false;
        };
        let Some(yesterday) = max_deletable_date(today) else {
            return false;
        };
        let Some(next_month) = open.month.step(direction, yesterday) else {
            return false;
        };
        self.settings_calendar = Some(SettingsCalendar {
            field: open.field,
            month: next_month,
        });
        true
    }

    pub(in crate::app::shell) fn select_settings_delete_date_state(
        &mut self,
        field: DeleteDateField,
        date: jiff::civil::Date,
        today: LocalDate,
    ) {
        match field {
            DeleteDateField::Start => self.settings.set_delete_start(date, today),
            DeleteDateField::End => self.settings.set_delete_end(date, today),
        }
        self.settings_calendar = None;
    }

    pub(in crate::app::shell) fn select_group(&mut self, index: usize) {
        self.settings_active_group = index;
        self.settings_index_open = false;
        self.settings_scroll_target = Some(index);
    }
}

impl SettingsScreen {
    pub(in crate::app::shell) fn panel_focus(&self) -> &gpui_kit::FocusHandle {
        &self.panel_focus
    }

    pub(in crate::app::shell) fn can_leave(
        &self,
        _: crate::app::shell::Page,
        _: &mut Context<Self>,
    ) -> crate::app::shell::page_lifecycle::LeaveOutcome {
        if self.selfreg_settings.can_close_dialog() {
            crate::app::shell::page_lifecycle::LeaveOutcome::Allow
        } else {
            crate::app::shell::page_lifecycle::LeaveOutcome::BlockAndPrompt
        }
    }

    pub(in crate::app::shell) fn deactivate(&mut self, cx: &mut Context<Self>) {
        self.close_source_dialog(cx);
    }

    pub(in crate::app::shell) fn dismiss_transient(
        &mut self,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.settings_index_open {
            self.dismiss_index(cx);
            return true;
        }
        if self.selfreg_settings.capture.take().is_some() {
            cx.notify();
            return true;
        }
        if !matches!(
            self.selfreg_settings.dialog,
            crate::model::selfreg::settings::SourceDialog::Closed
        ) {
            self.close_source_dialog(cx);
            return true;
        }
        if !matches!(
            self.settings.retention_confirm(),
            crate::model::RetentionConfirm::None
        ) || !matches!(
            self.settings.delete_confirm(),
            crate::model::DeleteRangeConfirm::None
        ) {
            self.cancel_title_retention(cx);
            self.cancel_delete_range(cx);
            return true;
        }
        if self.settings_calendar.take().is_some() {
            cx.notify();
            return true;
        }
        false
    }
    pub(in crate::app::shell) fn source_panel_open(&self) -> bool {
        matches!(
            self.selfreg_settings.dialog,
            crate::model::selfreg::settings::SourceDialog::Create(_)
        )
    }
    pub(in crate::app::shell) fn source_version(&self) -> wire::selfreg::SelfregVersion {
        self.selfreg_settings.source_version
    }
    pub(in crate::app::shell) fn reset_selfreg_instance(&mut self, cx: &mut Context<Self>) {
        self.reset_selfreg_instance_state();
        cx.notify();
    }
    pub(in crate::app::shell) fn reset_navigation(&mut self, cx: &mut Context<Self>) {
        self.reset_navigation_state();
        cx.notify();
    }
    pub(in crate::app::shell) fn dismiss_index(&mut self, cx: &mut Context<Self>) {
        if self.settings_index_open {
            self.settings_index_open = false;
            cx.notify();
        }
    }
    pub(in crate::app::shell) fn handle_priority_key(
        &mut self,
        event: &gpui_kit::KeyDownEvent,
        cx: &mut Context<Self>,
    ) -> bool {
        if event.keystroke.key == "escape" && self.settings_index_open {
            self.dismiss_index(cx);
            return true;
        }
        false
    }
    pub(in crate::app::shell) fn move_calendar_target(
        &mut self,
        _: calendar::CalendarTarget,
        direction: calendar::MonthDirection,
        cx: &mut Context<Self>,
    ) {
        self.move_settings_calendar(direction, cx);
    }
    pub(in crate::app::shell) fn select_calendar_date(
        &mut self,
        target: calendar::CalendarTarget,
        date: jiff::civil::Date,
        cx: &mut Context<Self>,
    ) {
        let field = match target {
            calendar::CalendarTarget::SettingsDeleteStart => DeleteDateField::Start,
            calendar::CalendarTarget::SettingsDeleteEnd => DeleteDateField::End,
            calendar::CalendarTarget::TodayDate => return,
        };
        self.select_settings_delete_date(field, date, cx);
    }
    pub(in crate::app::shell) fn dismiss_calendar(
        &mut self,
        _: calendar::CalendarTarget,
        cx: &mut Context<Self>,
    ) {
        self.settings_calendar = None;
        cx.notify();
    }
}
impl Render for SettingsScreen {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.sync_settings_selects_if_needed(window, cx);
        let tokens = self.tokens.clone();
        let ui = Widgets::new(&tokens, self.mode, self.text_scale);
        div()
            .flex()
            .flex_col()
            .size_full()
            .track_focus(&self.focus)
            .child(self.render_settings(&ui, self.arrangement, window, cx))
    }
}

impl SettingsScreen {
    pub(in crate::app::shell) fn connect(
        &mut self,
        link: crate::link::Link,
        cx: &mut Context<Self>,
    ) {
        self.link = Some(link);
        self.load_selfreg_settings(cx);
    }
    pub(in crate::app::shell) fn observe_recording_snapshot(
        &mut self,
        snapshot: &quartz_protocol::state::StateSnapshot,
        date_changed: bool,
        cx: &mut Context<Self>,
    ) {
        self.settings
            .sync_browser_streams(&snapshot.browser_streams);
        self.settings
            .sync_recording_state(snapshot.recording, snapshot.stop_reason);
        if date_changed {
            self.settings.on_logical_date_changed(snapshot.logical_date);
            self.settings_calendar = None;
        }
        cx.notify();
    }
    pub(in crate::app::shell) fn prepare_hide(&mut self, cx: &mut Context<Self>) {
        self.selfreg_settings.close_dialog();
        self.settings_calendar = None;
        cx.notify();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{app::runtime::ThemeBundle, format::Formatter, text_scale::TextScale};

    pub(super) fn page() -> SettingsScreen<()> {
        SettingsScreen::with_focus(
            SettingsContext {
                formatter: Formatter::new(quartz_i18n::Language::English),
                tokens: ThemeBundle::embedded().expect("embedded theme").tokens(),
                text_scale: TextScale::UNSCALED,
                today: jiff::civil::date(2026, 11, 21),
                first_weekday: Some(jiff::civil::Weekday::Monday),
                hour_cycle: Some(quartz_protocol::state::HourCycle::H24),
                mode: gpui_kit::component::ThemeMode::Light,
            },
            (),
            (),
        )
    }

    #[test]
    pub(super) fn page_owns_calendar_and_navigation_transients() {
        let mut page = page();
        assert!(page.toggle_settings_calendar_state(DeleteDateField::Start, page.today));
        page.select_settings_delete_date_state(
            DeleteDateField::Start,
            jiff::civil::date(2026, 11, 10),
            page.today,
        );
        assert_eq!(
            page.settings.delete_start(),
            Some(jiff::civil::date(2026, 11, 10))
        );
        assert!(page.settings_calendar.is_none());
        page.select_group(3);
        assert_eq!(page.settings_scroll_target, Some(3));
        page.settings_index_open = true;
        page.selfreg_settings.capture = Some(quartz_protocol::settings::HotkeyAction::Start);
        page.reset_navigation_state();
        assert!(!page.settings_index_open);
        assert!(page.selfreg_settings.capture.is_none());
    }

    #[test]
    pub(super) fn busy_source_dialog_blocks_navigation_and_closing() {
        let mut page = page();
        page.selfreg_settings.open_create();
        page.selfreg_settings.saving = true;
        assert!(!page.selfreg_settings.can_close_dialog());
        assert!(!page.close_source_dialog_state());
        assert!(matches!(
            page.selfreg_settings.dialog,
            crate::model::selfreg::settings::SourceDialog::Create(_)
        ));
        page.selfreg_settings.saving = false;
        assert!(page.close_source_dialog_state());
        assert!(page.selfreg_settings.can_close_dialog());
        assert!(matches!(
            page.selfreg_settings.dialog,
            crate::model::selfreg::settings::SourceDialog::Closed
        ));
    }

    #[test]
    pub(super) fn core_restart_resets_source_version_and_conflict_on_the_page() {
        let mut page = page();
        page.selfreg_settings.source_version = quartz_protocol::selfreg::SelfregVersion(9);
        page.selfreg_settings.conflicted = true;
        page.reset_selfreg_instance_state();
        assert_eq!(
            page.selfreg_settings.source_version,
            quartz_protocol::selfreg::SelfregVersion::default()
        );
        assert!(!page.selfreg_settings.conflicted);
    }

    #[test]
    pub(super) fn title_retention_selection_marks_page_inputs_dirty() {
        let mut page = page();
        let SettingsEffect::LoadSettings { generation } = page.settings.open() else {
            panic!("opening settings requests values");
        };
        let response = serde_json::from_str(include_str!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../quartz-protocol/tests/fixtures/settings.json"
        )))
        .expect("settings response fixture");
        page.settings.apply_loaded(generation, Ok(response));
        page.settings_selects.mark_synced();
        let effect = page.select_title_retention_state(TitleRetention::Days90);
        assert!(matches!(effect, SettingsEffect::None));
        assert!(matches!(
            page.settings.retention_confirm(),
            crate::model::RetentionConfirm::Pending {
                target: TitleRetention::Days90
            }
        ));
        assert!(page.settings_selects.is_dirty());
        page.settings_selects.mark_synced();
        page.cancel_title_retention_state();
        assert!(page.settings_selects.is_dirty());
        assert!(matches!(
            page.settings.retention_confirm(),
            crate::model::RetentionConfirm::None
        ));
    }

    #[test]
    pub(super) fn disabling_selfreg_clears_page_dialog_and_hotkey_capture() {
        let mut page = page();
        page.selfreg_settings
            .apply_settings(wire::settings::SelfregSettings {
                enabled: wire::settings::SelfregEnabled::Enabled,
                ..Default::default()
            });
        page.selfreg_settings.open_create();
        page.selfreg_settings.capture = Some(wire::settings::HotkeyAction::Start);
        page.selfreg_settings.source_version = wire::selfreg::SelfregVersion(9);
        page.selfreg_settings.conflicted = true;
        let snapshot = serde_json::from_value(serde_json::json!({
            "instance_id": "test", "version": 10, "enabled": false,
            "focus": [], "policies": [], "pending_count": 0,
            "logical_day": {"date": "2026-11-21", "start_utc_ms": 0, "end_utc_ms": 86400000}
        }))
        .expect("disabled snapshot");
        page.observe_selfreg_snapshot(&snapshot);
        assert!(!page.selfreg_settings.enabled());
        assert!(page.selfreg_settings.capture.is_none());
        assert!(!page.selfreg_settings.conflicted);
        assert_eq!(
            page.selfreg_settings.source_version,
            wire::selfreg::SelfregVersion::default()
        );
        assert!(matches!(
            page.selfreg_settings.dialog,
            crate::model::selfreg::settings::SourceDialog::Closed
        ));
    }
}
