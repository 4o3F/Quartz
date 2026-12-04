use super::*;

impl SettingsScreen {
    pub(in crate::app::shell::pages::settings) fn render_general_card(
        &self,
        ui: &Widgets<'_>,
        values: &SettingsValues,
        cx: &Context<Self>,
    ) -> AnyElement {
        let shell_formatter = self.context.env.read(cx).formatter;

        let saving = self.settings.save_activity() == SaveActivity::Saving;
        let mut card = ui.card().flex().flex_col().w_full().overflow_hidden();
        for (id, message, description, on, change, sub) in [
            (
                "settings-autostart",
                Msg::SettingsAutostartLabel,
                Some(Msg::SettingsAutostartDescription),
                values.autostart == wire::settings::AutostartEnabled::Enabled,
                GeneralSettingChange::Autostart(wire::settings::AutostartEnabled::from(
                    values.autostart != wire::settings::AutostartEnabled::Enabled,
                )),
                false,
            ),
            (
                "settings-resident",
                Msg::SettingsResidentLabel,
                Some(Msg::SettingsResidentDescription),
                values.ui.resident.enabled == wire::settings::ResidentEnabled::Enabled,
                GeneralSettingChange::Resident(wire::settings::ResidentEnabled::from(
                    values.ui.resident.enabled != wire::settings::ResidentEnabled::Enabled,
                )),
                false,
            ),
            (
                "settings-prewarm",
                Msg::SettingsPrewarmLabel,
                Some(Msg::SettingsPrewarmDescription),
                values.ui.prewarm.enabled == wire::settings::PrewarmEnabled::Enabled,
                GeneralSettingChange::PrewarmEnabled(wire::settings::PrewarmEnabled::from(
                    values.ui.prewarm.enabled != wire::settings::PrewarmEnabled::Enabled,
                )),
                true,
            ),
            (
                "settings-prewarm-battery",
                Msg::SettingsPrewarmBatteryLabel,
                None,
                values.ui.prewarm.on_battery == wire::settings::PrewarmOnBattery::Allowed,
                GeneralSettingChange::PrewarmOnBattery(wire::settings::PrewarmOnBattery::from(
                    values.ui.prewarm.on_battery != wire::settings::PrewarmOnBattery::Allowed,
                )),
                true,
            ),
        ] {
            if id == "settings-prewarm" && values.prewarm_visibility() != RowVisibility::Visible
                || id == "settings-prewarm-battery"
                    && values.prewarm_on_battery_visibility() != RowVisibility::Visible
            {
                continue;
            }
            let label = shell_formatter.text(if on {
                Msg::SettingsOn
            } else {
                Msg::SettingsOff
            });
            let control = ui
                .toggle(
                    id,
                    ToggleOptions {
                        on,
                        label: Some(&label),
                        busy: false,
                        state: if saving {
                            ControlState::Disabled
                        } else {
                            ControlState::Rest
                        },
                    },
                )
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.change_general_setting(change, cx);
                }));
            let control = div()
                .flex()
                .items_center()
                .gap(ui.metrics.space.l)
                .child(control)
                .when(id == "settings-resident", |body| {
                    body.child(ui.icon(
                        if values.prewarm_visibility() == RowVisibility::Visible {
                            IconName::ChevronUp
                        } else {
                            IconName::ChevronDown
                        },
                        Density::Compact,
                        ui.palette.text_secondary,
                    ))
                });
            card = card.child(
                self.render_setting_row(
                    ui,
                    message,
                    description
                        .map(|message| shell_formatter.text(message))
                        .unwrap_or_default(),
                    control.into_any_element(),
                    RowLayout {
                        indent: if sub {
                            RowIndent::Nested
                        } else {
                            RowIndent::TopLevel
                        },
                        divider: if id == "settings-autostart" {
                            RowDivider::None
                        } else {
                            RowDivider::Top
                        },
                    },
                    cx,
                ),
            );
        }
        for (label, control) in [
            (
                Msg::SettingsLanguageLabel,
                self.render_select_control(
                    ui,
                    "settings-language-select",
                    shell_formatter.text(Msg::SettingsLanguageLabel),
                    self.settings_selects.state.language.as_ref(),
                    self.settings.save_activity(),
                ),
            ),
            (
                Msg::SettingsHourCycleLabel,
                self.render_select_control(
                    ui,
                    "settings-hour-cycle-select",
                    shell_formatter.text(Msg::SettingsHourCycleLabel),
                    self.settings_selects.state.hour_cycle.as_ref(),
                    self.settings.save_activity(),
                ),
            ),
            (
                Msg::SettingsFirstWeekdayLabel,
                self.render_select_control(
                    ui,
                    "settings-first-weekday-select",
                    shell_formatter.text(Msg::SettingsFirstWeekdayLabel),
                    self.settings_selects.state.first_weekday.as_ref(),
                    self.settings.save_activity(),
                ),
            ),
        ] {
            card = card.child(self.render_setting_row(
                ui,
                label,
                String::new(),
                control,
                RowLayout {
                    indent: RowIndent::TopLevel,
                    divider: RowDivider::Top,
                },
                cx,
            ));
        }
        card.into_any_element()
    }

    pub(in crate::app::shell::pages::settings) fn render_recording_card(
        &self,
        ui: &Widgets<'_>,
        cx: &Context<Self>,
    ) -> AnyElement {
        let shell_formatter = self.context.env.read(cx).formatter;

        let label = shell_formatter.text(Msg::SettingsTitleRetentionLabel);
        ui.card()
            .w_full()
            .overflow_hidden()
            .child(self.render_setting_row(
                ui,
                Msg::SettingsTitleRetentionLabel,
                shell_formatter.text(Msg::SettingsTitleRetentionDescription),
                self.render_select_control(
                    ui,
                    "settings-title-retention-select",
                    label,
                    self.settings_selects.state.retention.as_ref(),
                    self.settings.save_activity(),
                ),
                RowLayout {
                    indent: RowIndent::TopLevel,
                    divider: RowDivider::None,
                },
                cx,
            ))
            .into_any_element()
    }
}
