//! State owned by the Settings page, including its input entities and dialogs.

use gpui_kit::ScrollHandle;
use quartz_protocol::{settings::TitleRetention, topic::LocalDate};

use super::{
    calendar::{CalendarMonth, MonthDirection},
    settings::{DeleteDateField, SettingsCalendar, SettingsSelects, selfreg::SelfregInputs},
    synced_input::SyncedInput,
};
use crate::model::{
    GeneralSettingChange, SettingsEffect, SettingsPage, max_deletable_date,
    selfreg::settings::SelfregSettingsCard,
};

/// Settings page state stored directly in the application shell.
#[derive(Debug)]
pub(super) struct SettingsScreen {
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
    pub(super) fn new() -> Self {
        Self {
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

    pub(super) fn change_general_setting(
        &mut self,
        change: GeneralSettingChange,
    ) -> SettingsEffect {
        let effect = self.settings.change_general(change);
        self.settings_selects.mark_dirty();
        effect
    }

    pub(super) fn select_title_retention(&mut self, target: TitleRetention) -> SettingsEffect {
        let effect = self.settings.select_title_retention(target);
        self.settings_selects.mark_dirty();
        effect
    }

    pub(super) fn confirm_title_retention(&mut self) -> SettingsEffect {
        let effect = self.settings.confirm_title_retention();
        self.settings_selects.mark_dirty();
        effect
    }

    pub(super) fn cancel_title_retention(&mut self) {
        self.settings.cancel_title_retention();
        self.settings_selects.mark_dirty();
    }

    /// Returns whether the caller should notify after changing the calendar.
    pub(super) fn toggle_settings_calendar(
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
    pub(super) fn move_settings_calendar(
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

    pub(super) fn select_settings_delete_date(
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

    pub(super) fn select_group(&mut self, index: usize) {
        self.settings_active_group = index;
        self.settings_index_open = false;
        self.settings_scroll_target = Some(index);
    }
}
