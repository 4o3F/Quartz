//! State owned by the Settings page, including its input entities and dialogs.

use crate::app::shell::coordination::{ShellSignal, ShellSignalOutcome};

use crate::app::widgets::Widgets;
use gpui_kit::{
    Context, FocusHandle, InteractiveElement as _, IntoElement, ParentElement as _, Render,
    ScrollHandle, Styled as _, Window, div,
};
use quartz_schema as wire;
use quartz_schema::{settings::TitleRetention, topic::LocalDate};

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

/// Settings page entity, including input subscriptions and local rendering.
#[derive(Debug)]
pub(crate) struct SettingsScreen {
    pub(in crate::app::shell) context: crate::app::shell::shell_context::PageContext,

    pub(super) focus: FocusHandle,
    pub(super) panel_focus: FocusHandle,

    #[cfg(feature = "preview")]
    pub(super) preview_scroll: Option<ScrollHandle>,
    pub(super) time_zone: Option<jiff::tz::TimeZone>,
    pub(super) settings_scroll: ScrollHandle,
    pub(super) settings_active_group: usize,
    pub(super) settings_scroll_target: Option<usize>,
    pub(super) settings_index_open: bool,
    pub(super) settings_backups_expanded: bool,
    pub(super) settings: SettingsPage,
    pub(super) mcp_config_copied: bool,
    pub(super) selfreg_settings: SelfregSettingsCard,
    pub(super) selfreg_inputs: SelfregInputs,
    pub(super) settings_selects: SyncedInput<SettingsSelects>,
    pub(super) settings_calendar: Option<SettingsCalendar>,
}

impl SettingsScreen {
    pub(in crate::app::shell) fn on_shell_signal(
        &mut self,
        signal: &ShellSignal<'_>,
        cx: &mut Context<Self>,
    ) -> ShellSignalOutcome {
        match signal {
            ShellSignal::Connected { .. } => self.connect(cx),
            ShellSignal::StateChanged {
                snapshot,
                previous_today,
            } => {
                self.observe_recording_snapshot(
                    snapshot,
                    *previous_today != snapshot.logical_date,
                    cx,
                );
            }
            ShellSignal::SelfregSnapshot(snapshot) => {
                self.observe_selfreg_snapshot(snapshot);
                cx.notify();
            }
            ShellSignal::SelfregInstanceChanged => self.reset_selfreg_instance(cx),
            ShellSignal::Hiding => self.prepare_hide(cx),
            ShellSignal::Shown => self.activate(cx),
            _ => {}
        }
        ShellSignalOutcome::None
    }
}

impl SettingsScreen {
    pub(in crate::app::shell) fn new(
        context: crate::app::shell::shell_context::PageContext,
        cx: &mut Context<Self>,
    ) -> Self {
        context.observe(crate::app::shell::Page::Settings, cx);

        cx.subscribe(
            &context.env,
            |this, _, _: &crate::app::shell::shell_context::FormatterChanged, _| {
                this.settings_selects.mark_dirty();
            },
        )
        .detach();

        Self {
            context,

            focus: cx.focus_handle(),
            panel_focus: cx.focus_handle(),

            #[cfg(feature = "preview")]
            preview_scroll: None,
            time_zone: None,
            settings_scroll: ScrollHandle::new(),
            settings_active_group: 0,
            settings_scroll_target: None,
            settings_index_open: false,
            settings_backups_expanded: true,
            settings: SettingsPage::new(),
            mcp_config_copied: false,
            selfreg_settings: Default::default(),
            selfreg_inputs: Default::default(),
            settings_selects: Default::default(),
            settings_calendar: None,
        }
    }
}

impl SettingsScreen {
    pub(in crate::app::shell) fn reset_selfreg_instance_state(&mut self) {
        self.selfreg_settings.source_version = quartz_schema::selfreg::SelfregVersion::default();
        self.selfreg_settings.conflicted = false;
    }
    pub(in crate::app::shell) fn reset_navigation_state(&mut self) {
        self.reset_mcp_state();
        self.settings_calendar = None;
        self.settings_index_open = false;
        self.selfreg_settings.capture = None;
    }
    pub(in crate::app::shell) fn change_general_setting_state(
        &mut self,
        change: GeneralSettingChange,
    ) -> SettingsEffect {
        self.mcp_config_copied = false;
        let effect = self.settings.change_general(change);
        self.settings_selects.mark_dirty();
        effect
    }

    pub(in crate::app::shell) fn select_title_retention_state(
        &mut self,
        target: TitleRetention,
    ) -> SettingsEffect {
        self.mcp_config_copied = false;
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
    pub(in crate::app::shell) fn panel_focus(&self, _: &gpui_kit::App) -> gpui_kit::FocusHandle {
        self.panel_focus.clone()
    }

    pub(in crate::app::shell) fn can_leave(
        &self,
        _: crate::app::shell::Page,
        _: crate::app::shell::page_lifecycle::LeaveDecision,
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
        self.reset_mcp_state();
    }

    pub(in crate::app::shell) fn dismiss_transient(
        &mut self,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.settings.mcp_privacy_confirm() == crate::model::McpPrivacyConfirm::Pending {
            self.cancel_mcp_privacy_state();
            cx.notify();
            return true;
        }
        if self.settings.mcp_write_confirm() == crate::model::McpWriteConfirm::Pending {
            self.cancel_mcp_write_state();
            cx.notify();
            return true;
        }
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
    pub(super) fn reset_selfreg_instance(&mut self, cx: &mut Context<Self>) {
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
        let shell_tokens = self.context.env.read(cx).tokens.clone();
        let shell_mode = self.context.env.read(cx).mode;
        let shell_text_scale = self.context.env.read(cx).text_scale;
        let shell_arrangement = self.context.nav.read(cx).arrangement;

        self.sync_settings_selects_if_needed(window, cx);
        let tokens = shell_tokens;
        let ui = Widgets::new(&tokens, shell_mode, shell_text_scale);
        div()
            .flex()
            .flex_col()
            .size_full()
            .track_focus(&self.focus)
            .child(self.render_settings(&ui, shell_arrangement, window, cx))
    }
}

impl SettingsScreen {
    pub(super) fn connect(&mut self, cx: &mut Context<Self>) {
        self.load_selfreg_settings(cx);
    }
    pub(super) fn observe_recording_snapshot(
        &mut self,
        snapshot: &quartz_schema::state::StateSnapshot,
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
    pub(super) fn prepare_hide(&mut self, cx: &mut Context<Self>) {
        self.reset_mcp_state();
        self.selfreg_settings.close_dialog();
        self.settings_calendar = None;
        cx.notify();
    }
}

impl SettingsScreen {
    pub(super) fn detect_mcp_binary() -> crate::model::McpBinaryStatus {
        use crate::model::McpBinaryStatus;
        let Ok(executable) = std::env::current_exe() else {
            return McpBinaryStatus::Unknown;
        };
        let Some(directory) = executable.parent() else {
            return McpBinaryStatus::Unknown;
        };
        let binary = directory.join("quartz-mcp.exe");
        let Some(path) = binary.to_str() else {
            return McpBinaryStatus::Unknown;
        };
        if binary.is_file() {
            McpBinaryStatus::Available(path.to_owned())
        } else {
            McpBinaryStatus::Missing(path.to_owned())
        }
    }

    pub(super) fn reset_mcp_state(&mut self) {
        self.cancel_mcp_privacy_state();
        self.cancel_mcp_write_state();
        self.mcp_config_copied = false;
    }

    pub(super) fn change_mcp_enabled_state(&mut self, enabled: bool) -> SettingsEffect {
        self.mcp_config_copied = false;
        let effect = self.settings.change_mcp_enabled(enabled);
        self.settings_selects.mark_dirty();
        effect
    }

    pub(super) fn select_mcp_privacy_state(
        &mut self,
        privacy: quartz_types::McpPrivacy,
    ) -> SettingsEffect {
        self.mcp_config_copied = false;
        let effect = self.settings.select_mcp_privacy(privacy);
        self.settings_selects.mark_dirty();
        effect
    }

    pub(super) fn confirm_mcp_privacy_state(&mut self) -> SettingsEffect {
        let effect = self.settings.confirm_mcp_privacy();
        self.settings_selects.mark_dirty();
        effect
    }

    pub(super) fn cancel_mcp_privacy_state(&mut self) {
        self.settings.cancel_mcp_privacy();
        self.settings_selects.mark_dirty();
    }

    pub(super) fn change_mcp_write_state(&mut self, allow_write: bool) -> SettingsEffect {
        self.mcp_config_copied = false;
        self.settings.change_mcp_write(allow_write)
    }

    pub(super) fn confirm_mcp_write_state(&mut self) -> SettingsEffect {
        self.settings.confirm_mcp_write()
    }

    pub(super) fn cancel_mcp_write_state(&mut self) {
        self.settings.cancel_mcp_write();
    }
}
