//! Settings groups and navigation use `docs/design/redesign/src/quartz/shell.tsx::FormPage`.
mod browser_about;
mod controls;
mod data;
mod general;
mod mcp;

pub(in crate::app::shell) mod selfreg;

use std::path::Path;

use gpui_kit::{
    AnyElement, AppContext as _, ClipboardItem, Context, Div, Entity, InteractiveElement as _,
    IntoElement, ParentElement as _, ScrollAnchor, SharedString, StatefulInteractiveElement as _,
    Styled as _, Window,
    assets::IconName,
    component::{
        Icon, IndexPath, Sizable as _,
        select::{Select, SelectEvent, SelectItem, SelectState},
        spinner::Spinner,
    },
    div,
    prelude::FluentBuilder as _,
    px,
};
use quartz_schema as wire;

use crate::{
    app::{
        icons::AppAssets,
        metrics::{Density, Ramp},
        open_folder::{open_folder, parent_directory},
        shell::{
            calendar::{CalendarMonth, CalendarPopover, CalendarTarget, MonthDirection},
            live::stop_reason_msg,
            pages::settings::SettingsScreen,
        },
        widgets::{
            ButtonContent, ChipTone, ControlState, InfoBarOptions, InfoBarStyle, RampExt as _,
            SettingOptions, SkeletonTone, ToggleOptions, Widgets,
        },
    },
    format::{Arg, Formatter, Msg},
    model::{
        BrowserHostDisplayStatus, BrowserHostsLoadState, CompactNotice, CoreStatusLoadState,
        DataInfoLoadState, DataInfoView, DataOperation, DeleteNotice, DeleteRangeConfirm,
        GeneralSettingChange, MAX_DELETE_RANGE_DAYS, RetentionConfirm, RowVisibility, SaveActivity,
        SettingsEffect, SettingsLoadState, SettingsValues, ValidateDeleteRangeError,
        browser_host_presentation, max_deletable_date,
    },
    request::{LoadDataError, LoadDataErrorCode, RequestCoreError},
};

/// Width of dropdown select controls on settings rows in logical pixels.
const SETTINGS_SELECT_WIDTH: f32 = 168.;
/// Minimum width of each date-range picker button in logical pixels.
const SETTINGS_DATE_FIELD_MIN_WIDTH: f32 = 120.;
/// Horizontal offset of the Settings date-range calendar popover relative to its field container.
const SETTINGS_CALENDAR_LEFT: f32 = 0.;
/// Diameter of the inline indeterminate busy spinner inside action buttons.
const BUSY_SPINNER_SIZE: f32 = 14.;
/// Number of placeholder rows shown while initial `settings.get` is in flight.
const SKELETON_ROW_COUNT: usize = 5;
/// Number of placeholder rows shown while initial `data.info` is in flight.
const DATA_SKELETON_ROW_COUNT: usize = 4;
/// Number of placeholder rows shown while initial `browser_hosts.status` is in flight.
const BROWSER_SKELETON_ROW_COUNT: usize = 3;
/// Static loading skeleton dimensions in logical pixels.
const SKELETON_LABEL_WIDTH: f32 = 160.;
const SKELETON_DESC_WIDTH: f32 = 260.;
const SKELETON_CONTROL_WIDTH: f32 = 80.;
const SKELETON_LABEL_HEIGHT: f32 = 14.;
const SKELETON_DESC_HEIGHT: f32 = 10.;
const SKELETON_CONTROL_HEIGHT: f32 = 20.;

/// Dropdown entities sharing the Settings page's synchronization request.
#[derive(Debug, Default)]
pub(in crate::app::shell) struct SettingsSelects {
    pub(super) language:
        Option<Entity<SelectState<Vec<SelectOption<wire::settings::UiLanguageSetting>>>>>,
    pub(super) hour_cycle:
        Option<Entity<SelectState<Vec<SelectOption<wire::settings::HourCycleSetting>>>>>,
    pub(super) first_weekday:
        Option<Entity<SelectState<Vec<SelectOption<wire::settings::FirstDayOfWeekSetting>>>>>,
    pub(super) mcp_privacy:
        Option<Entity<SelectState<Vec<SelectOption<quartz_types::McpPrivacy>>>>>,
    pub(super) retention:
        Option<Entity<SelectState<Vec<SelectOption<wire::settings::TitleRetention>>>>>,
}

/// Typed option item for gpui-component [`Select`] controls on the Settings page.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(in crate::app::shell) struct SelectOption<V> {
    pub(super) value: V,
    pub(super) label: SharedString,
}

impl<V: Clone + PartialEq> SelectItem for SelectOption<V> {
    type Value = V;

    fn title(&self) -> SharedString {
        self.label.clone()
    }

    fn value(&self) -> &Self::Value {
        &self.value
    }
}

/// Which endpoint of the Data group's date-range deletion picker currently owns the calendar flyout.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::app::shell) enum DeleteDateField {
    Start,
    End,
}

impl DeleteDateField {
    const fn calendar_target(self) -> CalendarTarget {
        match self {
            Self::Start => CalendarTarget::SettingsDeleteStart,
            Self::End => CalendarTarget::SettingsDeleteEnd,
        }
    }
}

/// Open calendar popover state for the Settings date-range deletion pickers.
#[derive(Debug, Clone, Copy)]
pub(in crate::app::shell) struct SettingsCalendar {
    pub(super) field: DeleteDateField,
    pub(super) month: CalendarMonth,
}

#[derive(Debug)]
pub(super) struct DeleteDateFieldSpec {
    field: DeleteDateField,
    label: String,
    selected: Option<wire::topic::LocalDate>,
    enabled: bool,
    today: wire::topic::LocalDate,
    yesterday: Option<wire::topic::LocalDate>,
    first_weekday: Option<jiff::civil::Weekday>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum RowIndent {
    TopLevel,
    Nested,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum RowDivider {
    None,
    Top,
}
#[derive(Debug, Clone, Copy)]
pub(super) struct RowLayout {
    pub indent: RowIndent,
    pub divider: RowDivider,
}

fn language_options(formatter: Formatter) -> Vec<SelectOption<wire::settings::UiLanguageSetting>> {
    vec![
        SelectOption {
            value: wire::settings::UiLanguageSetting::Auto,
            label: formatter.text(Msg::SettingsLanguageAuto).into(),
        },
        SelectOption {
            value: wire::settings::UiLanguageSetting::ZhCn,
            label: formatter.text(Msg::SettingsLanguageZhCn).into(),
        },
        SelectOption {
            value: wire::settings::UiLanguageSetting::En,
            label: formatter.text(Msg::SettingsLanguageEn).into(),
        },
    ]
}

fn hour_cycle_options(formatter: Formatter) -> Vec<SelectOption<wire::settings::HourCycleSetting>> {
    vec![
        SelectOption {
            value: wire::settings::HourCycleSetting::Auto,
            label: formatter.text(Msg::SettingsHourCycleAuto).into(),
        },
        SelectOption {
            value: wire::settings::HourCycleSetting::H12,
            label: formatter.text(Msg::SettingsHourCycleH12).into(),
        },
        SelectOption {
            value: wire::settings::HourCycleSetting::H24,
            label: formatter.text(Msg::SettingsHourCycleH24).into(),
        },
    ]
}

fn first_weekday_options(
    formatter: Formatter,
) -> Vec<SelectOption<wire::settings::FirstDayOfWeekSetting>> {
    vec![
        SelectOption {
            value: wire::settings::FirstDayOfWeekSetting::Auto,
            label: formatter.text(Msg::SettingsFirstWeekdayAuto).into(),
        },
        SelectOption {
            value: wire::settings::FirstDayOfWeekSetting::Monday,
            label: formatter.text(Msg::SettingsFirstWeekdayMonday).into(),
        },
        SelectOption {
            value: wire::settings::FirstDayOfWeekSetting::Tuesday,
            label: formatter.text(Msg::SettingsFirstWeekdayTuesday).into(),
        },
        SelectOption {
            value: wire::settings::FirstDayOfWeekSetting::Wednesday,
            label: formatter.text(Msg::SettingsFirstWeekdayWednesday).into(),
        },
        SelectOption {
            value: wire::settings::FirstDayOfWeekSetting::Thursday,
            label: formatter.text(Msg::SettingsFirstWeekdayThursday).into(),
        },
        SelectOption {
            value: wire::settings::FirstDayOfWeekSetting::Friday,
            label: formatter.text(Msg::SettingsFirstWeekdayFriday).into(),
        },
        SelectOption {
            value: wire::settings::FirstDayOfWeekSetting::Saturday,
            label: formatter.text(Msg::SettingsFirstWeekdaySaturday).into(),
        },
        SelectOption {
            value: wire::settings::FirstDayOfWeekSetting::Sunday,
            label: formatter.text(Msg::SettingsFirstWeekdaySunday).into(),
        },
    ]
}

fn title_retention_label(
    formatter: Formatter,
    retention: wire::settings::TitleRetention,
) -> String {
    formatter.text(match retention {
        wire::settings::TitleRetention::Forever => Msg::SettingsTitleRetentionForever,
        wire::settings::TitleRetention::Days30 => Msg::SettingsTitleRetention30d,
        wire::settings::TitleRetention::Days90 => Msg::SettingsTitleRetention90d,
        wire::settings::TitleRetention::Days365 => Msg::SettingsTitleRetention365d,
    })
}

fn title_retention_options(
    formatter: Formatter,
) -> Vec<SelectOption<wire::settings::TitleRetention>> {
    [
        wire::settings::TitleRetention::Forever,
        wire::settings::TitleRetention::Days30,
        wire::settings::TitleRetention::Days90,
        wire::settings::TitleRetention::Days365,
    ]
    .into_iter()
    .map(|value| SelectOption {
        value,
        label: title_retention_label(formatter, value).into(),
    })
    .collect()
}

fn option_index<V: PartialEq>(options: &[SelectOption<V>], value: &V) -> Option<IndexPath> {
    options
        .iter()
        .position(|option| option.value == *value)
        .map(|row| IndexPath::default().row(row))
}

const fn browser_name_msg(browser: wire::browser::BrowserKind) -> Msg {
    match browser {
        wire::browser::BrowserKind::Chrome => Msg::SettingsBrowserNameChrome,
        wire::browser::BrowserKind::Edge => Msg::SettingsBrowserNameEdge,
        wire::browser::BrowserKind::Firefox => Msg::SettingsBrowserNameFirefox,
    }
}

const fn browser_status_msg(status: BrowserHostDisplayStatus) -> Msg {
    match status {
        BrowserHostDisplayStatus::Connected => Msg::SettingsBrowserStatusConnected,
        BrowserHostDisplayStatus::NotConnected => Msg::SettingsBrowserStatusNotConnected,
        BrowserHostDisplayStatus::NeedsRepair => Msg::SettingsBrowserStatusNeedsRepair,
        BrowserHostDisplayStatus::HostMissing => Msg::SettingsBrowserStatusHostMissing,
    }
}

impl SettingsScreen {
    /// Loads settings, data info, browser host status, and core status whenever the Settings page opens.
    pub(in crate::app::shell) fn activate(&mut self, cx: &mut Context<Self>) {
        self.settings_calendar = None;
        self.reset_mcp_state();
        self.settings.set_mcp_binary(Self::detect_mcp_binary());
        self.load_selfreg_settings(cx);
        let settings_effect = self.settings.open();
        let data_effect = self.settings.load_data_info();
        let browser_effect = self.settings.load_browser_hosts();
        let status_effect = self.settings.load_core_status();
        self.run_settings_effect(settings_effect, cx);
        self.run_settings_effect(data_effect, cx);
        self.run_settings_effect(browser_effect, cx);
        self.run_settings_effect(status_effect, cx);
        cx.notify();
    }

    pub(super) fn retry_settings(&mut self, cx: &mut Context<Self>) {
        let effect = self.settings.open();
        self.run_settings_effect(effect, cx);
        cx.notify();
    }

    pub(super) fn retry_data_info(&mut self, cx: &mut Context<Self>) {
        let effect = self.settings.load_data_info();
        self.run_settings_effect(effect, cx);
        cx.notify();
    }

    pub(super) fn retry_core_status(&mut self, cx: &mut Context<Self>) {
        let effect = self.settings.load_core_status();
        self.run_settings_effect(effect, cx);
        cx.notify();
    }

    pub(super) fn retry_browser_hosts(&mut self, cx: &mut Context<Self>) {
        let effect = self.settings.load_browser_hosts();
        self.run_settings_effect(effect, cx);
        cx.notify();
    }

    pub(super) fn change_general_setting(
        &mut self,
        change: GeneralSettingChange,
        cx: &mut Context<Self>,
    ) {
        let effect = self.change_general_setting_state(change);
        self.run_settings_effect(effect, cx);
        cx.notify();
    }

    pub(super) fn select_title_retention(
        &mut self,
        target: wire::settings::TitleRetention,
        cx: &mut Context<Self>,
    ) {
        let effect = self.select_title_retention_state(target);
        self.run_settings_effect(effect, cx);
        cx.notify();
    }

    pub(super) fn confirm_title_retention(&mut self, cx: &mut Context<Self>) {
        let effect = self.confirm_title_retention_state();
        self.run_settings_effect(effect, cx);
        cx.notify();
    }

    pub(in crate::app::shell) fn cancel_title_retention(&mut self, cx: &mut Context<Self>) {
        self.cancel_title_retention_state();
        cx.notify();
    }

    pub(super) fn start_manual_backup(&mut self, cx: &mut Context<Self>) {
        let effect = self.settings.start_backup();
        self.run_settings_effect(effect, cx);
        cx.notify();
    }

    pub(super) fn start_database_compact(&mut self, cx: &mut Context<Self>) {
        let effect = self.settings.start_compact();
        self.run_settings_effect(effect, cx);
        cx.notify();
    }

    pub(super) fn toggle_settings_calendar(
        &mut self,
        field: DeleteDateField,
        cx: &mut Context<Self>,
    ) {
        let shell_first_weekday = self.context.env.read(cx).first_weekday;
        let shell_today = self.context.env.read(cx).today;

        if shell_first_weekday.is_none() {
            return;
        }
        let today = shell_today;
        if self.toggle_settings_calendar_state(field, today) {
            cx.notify();
        }
    }

    pub(in crate::app::shell) fn move_settings_calendar(
        &mut self,
        direction: MonthDirection,
        cx: &mut Context<Self>,
    ) {
        let shell_today = self.context.env.read(cx).today;

        let today = shell_today;
        if self.move_settings_calendar_state(direction, today) {
            cx.notify();
        }
    }

    pub(in crate::app::shell) fn select_settings_delete_date(
        &mut self,
        field: DeleteDateField,
        date: jiff::civil::Date,
        cx: &mut Context<Self>,
    ) {
        let shell_today = self.context.env.read(cx).today;

        let today = shell_today;
        self.select_settings_delete_date_state(field, date, today);
        cx.notify();
    }

    pub(super) fn request_delete_range(&mut self, cx: &mut Context<Self>) {
        let shell_today = self.context.env.read(cx).today;

        self.settings_calendar = None;
        let today = shell_today;
        self.settings.request_delete_range(today);
        cx.notify();
    }

    pub(in crate::app::shell) fn cancel_delete_range(&mut self, cx: &mut Context<Self>) {
        self.settings.cancel_delete_range();
        cx.notify();
    }

    pub(super) fn confirm_delete_range(&mut self, cx: &mut Context<Self>) {
        let shell_today = self.context.env.read(cx).today;

        let today = shell_today;
        let effect = self.settings.confirm_delete_range(today);
        self.run_settings_effect(effect, cx);
        cx.notify();
    }

    pub(super) fn run_settings_effect(&mut self, effect: SettingsEffect, cx: &mut Context<Self>) {
        let shell_link = self.context.env.read(cx).link.clone();

        match effect {
            SettingsEffect::None => {}
            SettingsEffect::LoadSettings { generation } => {
                let Some(link) = shell_link.clone() else {
                    self.settings.apply_loaded(
                        generation,
                        Err(LoadDataError::from(RequestCoreError::Disconnected)),
                    );
                    self.settings_selects.mark_dirty();
                    return;
                };
                cx.spawn(async move |this, cx| {
                    let result = link.get_settings().await;
                    let _ = this.update(cx, |this, cx| {
                        this.settings.apply_loaded(generation, result);
                        this.settings_selects.mark_dirty();
                        cx.notify();
                    });
                })
                .detach();
            }
            SettingsEffect::SaveSettings {
                request,
                generation,
            } => {
                let Some(link) = shell_link.clone() else {
                    self.settings.apply_saved(
                        generation,
                        Err(LoadDataError::from(RequestCoreError::Disconnected)),
                    );
                    self.settings_selects.mark_dirty();
                    return;
                };
                cx.spawn(async move |this, cx| {
                    let result = link.set_settings(request).await;
                    let _ = this.update(cx, |this, cx| {
                        this.settings.apply_saved(generation, result);
                        this.settings_selects.mark_dirty();
                        cx.notify();
                    });
                })
                .detach();
            }
            SettingsEffect::LoadDataInfo { generation } => {
                let Some(link) = shell_link.clone() else {
                    self.settings.apply_data_info_loaded(
                        generation,
                        Err(LoadDataError::from(RequestCoreError::Disconnected)),
                    );
                    return;
                };
                cx.spawn(async move |this, cx| {
                    let result = link.get_data_info().await;
                    let _ = this.update(cx, |this, cx| {
                        this.settings.apply_data_info_loaded(generation, result);
                        cx.notify();
                    });
                })
                .detach();
            }
            SettingsEffect::LoadCoreStatus { generation } => {
                let Some(link) = shell_link.clone() else {
                    self.settings.apply_core_status_loaded(
                        generation,
                        Err(LoadDataError::from(RequestCoreError::Disconnected)),
                    );
                    return;
                };
                cx.spawn(async move |this, cx| {
                    let result = link.get_core_status().await;
                    let _ = this.update(cx, |this, cx| {
                        this.settings.apply_core_status_loaded(generation, result);
                        cx.notify();
                    });
                })
                .detach();
            }
            SettingsEffect::Backup { generation } => {
                let Some(link) = shell_link.clone() else {
                    let follow_up = self.settings.apply_backup_finished(
                        generation,
                        Err(LoadDataError::from(RequestCoreError::Disconnected)),
                    );
                    self.run_settings_effect(follow_up, cx);
                    return;
                };
                cx.spawn(async move |this, cx| {
                    let result = link.create_backup().await;
                    let _ = this.update(cx, |this, cx| {
                        let follow_up = this.settings.apply_backup_finished(generation, result);
                        this.run_settings_effect(follow_up, cx);
                        cx.notify();
                    });
                })
                .detach();
            }
            SettingsEffect::Compact { generation } => {
                let Some(link) = shell_link.clone() else {
                    let follow_up = self.settings.apply_compact_finished(
                        generation,
                        Err(LoadDataError::from(RequestCoreError::Disconnected)),
                    );
                    self.run_settings_effect(follow_up, cx);
                    return;
                };
                cx.spawn(async move |this, cx| {
                    let result = link.compact_database().await;
                    let _ = this.update(cx, |this, cx| {
                        let follow_up = this.settings.apply_compact_finished(generation, result);
                        this.run_settings_effect(follow_up, cx);
                        cx.notify();
                    });
                })
                .detach();
            }
            SettingsEffect::DeleteRange {
                request,
                generation,
            } => {
                let Some(link) = shell_link.clone() else {
                    let follow_up = self.settings.apply_delete_finished(
                        generation,
                        Err(LoadDataError::from(RequestCoreError::Disconnected)),
                    );
                    self.run_settings_effect(follow_up, cx);
                    return;
                };
                cx.spawn(async move |this, cx| {
                    let result = link.delete_data_range(request).await;
                    let _ = this.update(cx, |this, cx| {
                        let follow_up = this.settings.apply_delete_finished(generation, result);
                        this.run_settings_effect(follow_up, cx);
                        cx.notify();
                    });
                })
                .detach();
            }
            SettingsEffect::LoadBrowserHosts { generation } => {
                let Some(link) = shell_link.clone() else {
                    self.settings.apply_browser_hosts_loaded(
                        generation,
                        Err(LoadDataError::from(RequestCoreError::Disconnected)),
                    );
                    return;
                };
                cx.spawn(async move |this, cx| {
                    let result = link.get_browser_hosts().await;
                    let _ = this.update(cx, |this, cx| {
                        this.settings.apply_browser_hosts_loaded(generation, result);
                        cx.notify();
                    });
                })
                .detach();
            }
        }
    }

    /// Lazily initializes and synchronizes the Settings dropdown `SelectState` entities from model
    /// state and current UI language.
    pub(in crate::app::shell) fn sync_settings_selects_if_needed(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let shell_formatter = self.context.env.read(cx).formatter;

        let Some(values) = self.settings.values().copied() else {
            return;
        };
        let needs_sync = self.settings_selects.is_dirty();

        let language_items = language_options(shell_formatter);
        match &self.settings_selects.state.language {
            None => {
                let selected = option_index(&language_items, &values.ui.language);
                let state = cx.new(|cx| SelectState::new(language_items, selected, window, cx));
                cx.subscribe(
                    &state,
                    |this,
                     _,
                     event: &SelectEvent<Vec<SelectOption<wire::settings::UiLanguageSetting>>>,
                     cx| {
                        if let SelectEvent::Confirm(Some(value)) = event {
                            this.change_general_setting(GeneralSettingChange::Language(*value), cx);
                        }
                    },
                )
                .detach();
                self.settings_selects.state.language = Some(state);
            }
            Some(state) if needs_sync => {
                let selected = values.ui.language;
                state.update(cx, |state, cx| {
                    state.set_items(language_items, window, cx);
                    state.set_selected_value(&selected, window, cx);
                });
            }
            Some(_) => {}
        }

        let hour_cycle_items = hour_cycle_options(shell_formatter);
        match &self.settings_selects.state.hour_cycle {
            None => {
                let selected = option_index(&hour_cycle_items, &values.ui.hour_cycle);
                let state = cx.new(|cx| SelectState::new(hour_cycle_items, selected, window, cx));
                cx.subscribe(
                    &state,
                    |this,
                     _,
                     event: &SelectEvent<Vec<SelectOption<wire::settings::HourCycleSetting>>>,
                     cx| {
                        if let SelectEvent::Confirm(Some(value)) = event {
                            this.change_general_setting(
                                GeneralSettingChange::HourCycle(*value),
                                cx,
                            );
                        }
                    },
                )
                .detach();
                self.settings_selects.state.hour_cycle = Some(state);
            }
            Some(state) if needs_sync => {
                let selected = values.ui.hour_cycle;
                state.update(cx, |state, cx| {
                    state.set_items(hour_cycle_items, window, cx);
                    state.set_selected_value(&selected, window, cx);
                });
            }
            Some(_) => {}
        }

        let first_weekday_items = first_weekday_options(shell_formatter);
        match &self.settings_selects.state.first_weekday {
            None => {
                let selected = option_index(&first_weekday_items, &values.ui.first_day_of_week);
                let state =
                    cx.new(|cx| SelectState::new(first_weekday_items, selected, window, cx));
                cx.subscribe(
                    &state,
                    |this,
                     _,
                     event: &SelectEvent<
                        Vec<SelectOption<wire::settings::FirstDayOfWeekSetting>>,
                    >,
                     cx| {
                        if let SelectEvent::Confirm(Some(value)) = event {
                            this.change_general_setting(
                                GeneralSettingChange::FirstDayOfWeek(*value),
                                cx,
                            );
                        }
                    },
                )
                .detach();
                self.settings_selects.state.first_weekday = Some(state);
            }
            Some(state) if needs_sync => {
                let selected = values.ui.first_day_of_week;
                state.update(cx, |state, cx| {
                    state.set_items(first_weekday_items, window, cx);
                    state.set_selected_value(&selected, window, cx);
                });
            }
            Some(_) => {}
        }

        let displayed_retention = self
            .settings
            .displayed_title_retention()
            .unwrap_or(values.title_retention);
        let retention_items = title_retention_options(shell_formatter);
        match &self.settings_selects.state.retention {
            None => {
                let selected = option_index(&retention_items, &displayed_retention);
                let state = cx.new(|cx| SelectState::new(retention_items, selected, window, cx));
                cx.subscribe(
                    &state,
                    |this,
                     _,
                     event: &SelectEvent<Vec<SelectOption<wire::settings::TitleRetention>>>,
                     cx| {
                        if let SelectEvent::Confirm(Some(value)) = event {
                            this.select_title_retention(*value, cx);
                        }
                    },
                )
                .detach();
                self.settings_selects.state.retention = Some(state);
            }
            Some(state) if needs_sync => {
                state.update(cx, |state, cx| {
                    state.set_items(retention_items, window, cx);
                    state.set_selected_value(&displayed_retention, window, cx);
                });
            }
            Some(_) => {}
        }

        self.sync_mcp_select(needs_sync, shell_formatter, window, cx);
        self.settings_selects.mark_synced();
    }

    pub(super) fn backup_time_zone(&self) -> Option<jiff::tz::TimeZone> {
        self.time_zone
            .clone()
            .or_else(|| jiff::tz::TimeZone::try_system().ok())
    }

    /// Renders the group index and full-width setting cards.
    /// Page structure from `docs/design/redesign/src/quartz/shell.tsx::FormPage`.
    pub(in crate::app::shell) fn render_settings(
        &mut self,
        ui: &Widgets<'_>,
        arrangement: crate::layout::ChartArrangement,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let shell_formatter = self.context.env.read(cx).formatter;

        let general_card: AnyElement = match self.settings.state() {
            SettingsLoadState::Loading => self.render_settings_loading_card(ui, SKELETON_ROW_COUNT),
            SettingsLoadState::Failed(_) => self.render_settings_loading_card(ui, 4),
            SettingsLoadState::Ready(values) => self.render_general_card(ui, values, cx),
        };

        let recording_card: Option<AnyElement> = match self.settings.state() {
            SettingsLoadState::Loading => Some(self.render_settings_loading_card(ui, 1)),
            SettingsLoadState::Failed(_) => None,
            SettingsLoadState::Ready(_) => Some(self.render_recording_card(ui, cx)),
        };

        let data_card = self.render_data_card(ui, cx);
        let browser_card = self.render_browser_card(ui, cx);
        let mcp_card = self.render_mcp_card(ui, cx);
        let about_card = self.render_about_card(ui, cx);

        let mut cards = vec![(Msg::SettingsGroupGeneral, general_card)];
        if let Some(recording) = recording_card {
            cards.push((Msg::SettingsGroupRecording, recording));
        }
        cards.push((Msg::SelfregGroup, self.render_selfreg_cards(ui, cx)));
        cards.extend([
            (Msg::SettingsGroupData, data_card),
            (Msg::SettingsGroupBrowser, browser_card),
            (Msg::SettingsGroupMcp, mcp_card),
            (Msg::SettingsGroupAbout, about_card),
        ]);
        if matches!(self.settings.state(), SettingsLoadState::Failed(_)) {
            cards.truncate(1);
        }
        let scroll = &self.settings_scroll;
        #[cfg(feature = "preview")]
        let scroll = self.preview_scroll.as_ref().unwrap_or(scroll);
        let index_items = div().flex().flex_col().gap(ui.metrics.space.xs).children(
            [
                Msg::SettingsGroupGeneral,
                Msg::SettingsGroupRecording,
                Msg::SelfregGroup,
                Msg::SettingsGroupData,
                Msg::SettingsGroupBrowser,
                Msg::SettingsGroupMcp,
                Msg::SettingsGroupAbout,
            ]
            .iter()
            .enumerate()
            .map(|(index, heading)| {
                let selected = index == self.settings_active_group;
                ui.button_in_state(
                    ("settings-group-link", index),
                    Density::Compact,
                    ButtonContent::Label(shell_formatter.text(*heading)),
                    crate::app::widgets::ButtonStyle::Subtle,
                    if selected {
                        crate::app::widgets::ControlState::Hover
                    } else {
                        crate::app::widgets::ControlState::Rest
                    },
                )
                .relative()
                .justify_start()
                .min_h(px(26.))
                .py(px(3.))
                .px(ui.metrics.space.m)
                .w_full()
                .when(selected, |button| {
                    button.child(
                        ui.indicator_bar(ui.palette.accent_fill, px(16.))
                            .top(gpui_kit::relative(0.5))
                            .mt(-px(8.)),
                    )
                })
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.select_group(index);
                    cx.notify();
                }))
            }),
        );
        let index = if arrangement == crate::layout::ChartArrangement::Stacked {
            let active = cards
                .get(self.settings_active_group)
                .or_else(|| cards.first())
                .map(|(heading, _)| *heading)
                .unwrap_or(Msg::SettingsGroupGeneral);
            div()
                .id("settings-compact-index")
                .relative()
                .on_any_mouse_down(|_, _, cx| cx.stop_propagation())
                .child(
                    ui.button(
                        "settings-index-toggle",
                        Density::Standard,
                        ButtonContent::IconLabel(
                            IconName::ChevronDown,
                            shell_formatter.text(active),
                        ),
                    )
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.settings_index_open = !this.settings_index_open;
                        cx.notify();
                    })),
                )
                .when(self.settings_index_open, |index| {
                    index.child(gpui_kit::deferred(
                        ui.menu()
                            .id("settings-index-menu")
                            .max_h(px(180.))
                            .overflow_y_scroll()
                            .absolute()
                            .left(px(0.))
                            .top(
                                ui.metrics.density(Density::Standard).control_height
                                    + ui.metrics.space.xs,
                            )
                            .child(index_items),
                    ))
                })
                .into_any_element()
        } else {
            index_items.into_any_element()
        };
        let target = self.settings_scroll_target.take();
        let groups = div()
            .flex()
            .flex_col()
            .gap(ui.metrics.rhythm.section_gap)
            .min_w(px(0.))
            .children(
                cards
                    .into_iter()
                    .enumerate()
                    .map(|(index, (heading, card))| {
                        let description = match heading {
                            Msg::SelfregGroup => {
                                Some(shell_formatter.text(Msg::SelfregDescription))
                            }
                            Msg::SettingsGroupMcp => {
                                Some(shell_formatter.text(Msg::SettingsMcpHint))
                            }
                            Msg::SettingsGroupBrowser => {
                                Some(shell_formatter.text(Msg::SettingsBrowserHint))
                            }
                            _ => None,
                        };
                        let anchor = (target == Some(index))
                            .then(|| ScrollAnchor::for_handle(scroll.clone()));
                        if let Some(anchor) = &anchor {
                            anchor.scroll_to(window, cx);
                            let scroll = scroll.clone();
                            // ScrollMark's offset and the section gap leave 48 px before the title.
                            let inset = ui.metrics.space.xxl * 2.;
                            window.on_next_frame(move |window, _| {
                                scroll
                                    .set_offset(gpui_kit::point(px(0.), scroll.offset().y + inset));
                                window.refresh();
                            });
                        }
                        ui.settings_group(
                            ("settings-group", index),
                            &shell_formatter.text(heading),
                            description.as_deref(),
                        )
                        .relative()
                        .flex_shrink_0()
                        .anchor_scroll(anchor)
                        .child(card)
                    }),
            );
        let head = ui.page_head(
            crate::app::widgets::HeaderOptions {
                title: &shell_formatter.text(Msg::NavSettings),
                description: None,
                meta: None,
            },
            div(),
            None,
        );
        let banner = match self.settings.state() {
            SettingsLoadState::Failed(error) => {
                Some(self.render_settings_failed_card(ui, error, cx))
            }
            _ => None,
        };
        let page = ui.form_page(head, banner, arrangement, index, groups, scroll);
        page.id("settings-scroll")
            .track_scroll(scroll)
            .flex_1()
            .min_h(px(0.))
            .h_full()
            .overflow_y_scroll()
            .overflow_x_hidden()
            .on_scroll(cx.listener(|_, _, window, cx| {
                let entity = cx.entity();
                window.defer(cx, move |_, cx| entity.update(cx, |_, cx| cx.notify()));
            }))
    }

    pub(in crate::app::shell) fn render_settings_dialog(
        &self,
        ui: &Widgets<'_>,
        cx: &Context<Self>,
    ) -> Option<AnyElement> {
        let shell_formatter = self.context.env.read(cx).formatter;

        if self.settings.mcp_privacy_confirm() == crate::model::McpPrivacyConfirm::Pending {
            return Some(self.render_mcp_privacy_dialog(ui, cx));
        }
        if self.settings.mcp_write_confirm() == crate::model::McpWriteConfirm::Pending {
            return Some(self.render_mcp_write_dialog(ui, cx));
        }

        let cancel = ui
            .button(
                "settings-confirm-cancel",
                Density::Standard,
                ButtonContent::Label(shell_formatter.text(Msg::SettingsCancel)),
            )
            .on_click(cx.listener(|this, _, _, cx| {
                this.cancel_title_retention(cx);
                this.cancel_delete_range(cx);
            }));
        let (title, content, confirm) =
            match (
                self.settings.retention_confirm(),
                self.settings.delete_confirm(),
            ) {
                (RetentionConfirm::Pending { target }, _) => (
                    Msg::SettingsRetentionDialogTitle,
                    div()
                        .flex()
                        .flex_col()
                        .gap(ui.metrics.space.m)
                        .child(shell_formatter.text_with(
                            Msg::SettingsRetentionDialogChange,
                            &[
                                Arg::Start.with(&title_retention_label(
                                    shell_formatter,
                                    self.settings.values().map_or(
                                        wire::settings::TitleRetention::Forever,
                                        |values| values.title_retention,
                                    ),
                                )),
                                Arg::End.with(&title_retention_label(shell_formatter, target)),
                            ],
                        ))
                        .child(
                            div()
                                .text_color(ui.palette.text_secondary)
                                .child(shell_formatter.text(Msg::SettingsRetentionDialogHelp)),
                        ),
                    self.destructive_button(
                        ui,
                        "settings-retention-confirm",
                        Density::Standard,
                        shell_formatter.text(Msg::SettingsTitleRetentionConfirmAction),
                    )
                    .on_click(cx.listener(|this, _, _, cx| this.confirm_title_retention(cx))),
                ),
                (_, DeleteRangeConfirm::Pending(range)) => (
                    Msg::SettingsDeleteDialogTitle,
                    div()
                        .flex()
                        .flex_col()
                        .gap(ui.metrics.space.m)
                        .child(shell_formatter.text_with(
                            Msg::SettingsDataDeleteConfirmPrompt,
                            &[
                                Arg::Range.with(&format!(
                                    "{} – {}",
                                    range.start_inclusive, range.end_inclusive
                                )),
                                Arg::Count.with(&range.days.to_string()),
                            ],
                        ))
                        .child(
                            div()
                                .text_color(ui.palette.text_secondary)
                                .child(shell_formatter.text(Msg::SettingsDeleteDialogHelp)),
                        ),
                    ui.button_in_state(
                        "settings-delete-confirm",
                        Density::Standard,
                        ButtonContent::IconLabel(
                            IconName::Trash,
                            shell_formatter.text_with(
                                Msg::SettingsDeleteDialogAction,
                                &[Arg::Count.with(&range.days.to_string())],
                            ),
                        ),
                        crate::app::widgets::ButtonStyle::Danger,
                        ControlState::Rest,
                    )
                    .on_click(cx.listener(|this, _, _, cx| this.confirm_delete_range(cx))),
                ),
                _ => return None,
            };
        Some(
            ui.dialog_smoke(ui.dialog(&shell_formatter.text(title), content, [cancel, confirm]))
                .on_any_mouse_down(|_, _, cx| cx.stop_propagation())
                .into_any_element(),
        )
    }
}
