use super::*;
use crate::model::{McpBinaryStatus, build_claude_desktop_config_json};
use quartz_types::McpPrivacy;

impl SettingsScreen {
    pub(super) fn sync_mcp_select(
        &mut self,
        needs_sync: bool,
        formatter: Formatter,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(selected) = self.settings.displayed_mcp_privacy() else {
            return;
        };
        let items = [
            (McpPrivacy::Aggregate, Msg::SettingsMcpPrivacyAggregate),
            (McpPrivacy::Detailed, Msg::SettingsMcpPrivacyDetailed),
        ]
        .into_iter()
        .map(|(value, message)| SelectOption {
            value,
            label: formatter.text(message).into(),
        })
        .collect::<Vec<_>>();
        match &self.settings_selects.state.mcp_privacy {
            None => {
                let index = option_index(&items, &selected);
                let state = cx.new(|cx| SelectState::new(items, index, window, cx));
                cx.subscribe(
                    &state,
                    |this, _, event: &SelectEvent<Vec<SelectOption<McpPrivacy>>>, cx| {
                        if let SelectEvent::Confirm(Some(value)) = event {
                            let effect = this.select_mcp_privacy_state(*value);
                            this.run_settings_effect(effect, cx);
                            cx.notify();
                        }
                    },
                )
                .detach();
                self.settings_selects.state.mcp_privacy = Some(state);
            }
            Some(state) if needs_sync => {
                state.update(cx, |state, cx| {
                    state.set_items(items, window, cx);
                    state.set_selected_value(&selected, window, cx);
                });
            }
            Some(_) => {}
        }
    }

    pub(super) fn render_mcp_card(&self, ui: &Widgets<'_>, cx: &Context<Self>) -> AnyElement {
        let Some(values) = self.settings.values() else {
            return self.render_settings_loading_card(ui, 1);
        };
        let formatter = self.context.env.read(cx).formatter;
        let enabled = values.mcp.enabled;
        let label = formatter.text(if enabled {
            Msg::SettingsOn
        } else {
            Msg::SettingsOff
        });
        let saving = self.settings.save_activity() == SaveActivity::Saving;
        let toggle = ui
            .toggle(
                "settings-mcp-enabled",
                ToggleOptions {
                    on: enabled,
                    label: Some(&label),
                    busy: self.settings.saving_mcp_enabled(),
                    state: if saving {
                        ControlState::Disabled
                    } else {
                        ControlState::Rest
                    },
                },
            )
            .on_click(cx.listener(move |this, _, _, cx| {
                let effect = this.change_mcp_enabled_state(!enabled);
                this.run_settings_effect(effect, cx);
                cx.notify();
            }));
        let mut card = ui
            .card()
            .flex()
            .flex_col()
            .w_full()
            .overflow_hidden()
            .child(self.render_setting_row(
                ui,
                Msg::SettingsMcpEnabledLabel,
                formatter.text(Msg::SettingsMcpEnabledDescription),
                toggle.into_any_element(),
                RowLayout {
                    indent: RowIndent::TopLevel,
                    divider: RowDivider::None,
                },
                cx,
            ));
        if values.mcp_subrows_visibility() == RowVisibility::Visible {
            let privacy = self.render_select_control(
                ui,
                "settings-mcp-privacy",
                formatter.text(Msg::SettingsMcpPrivacyLabel),
                self.settings_selects.state.mcp_privacy.as_ref(),
                self.settings.save_activity(),
            );
            let allow_write = values.mcp.allow_write;
            let write_label = formatter.text(if allow_write {
                Msg::SettingsOn
            } else {
                Msg::SettingsOff
            });
            let write_toggle = ui
                .toggle(
                    "settings-mcp-write",
                    ToggleOptions {
                        on: allow_write,
                        label: Some(&write_label),
                        busy: self.settings.saving_mcp_write(),
                        state: if saving {
                            ControlState::Disabled
                        } else {
                            ControlState::Rest
                        },
                    },
                )
                .on_click(cx.listener(move |this, _, _, cx| {
                    let effect = this.change_mcp_write_state(!allow_write);
                    this.run_settings_effect(effect, cx);
                    cx.notify();
                }))
                .into_any_element();
            let available = matches!(self.settings.mcp_binary(), McpBinaryStatus::Available(_));
            let copy = ui
                .button_in_state(
                    "settings-mcp-copy",
                    Density::Standard,
                    ButtonContent::IconLabel(
                        if self.mcp_config_copied {
                            IconName::Check
                        } else {
                            IconName::Copy
                        },
                        formatter.text(if self.mcp_config_copied {
                            Msg::SettingsMcpConfigCopied
                        } else {
                            Msg::SettingsMcpConfigCopy
                        }),
                    ),
                    crate::app::widgets::ButtonStyle::Standard,
                    if available {
                        ControlState::Rest
                    } else {
                        ControlState::Disabled
                    },
                )
                .on_click(cx.listener(|this, _, _, cx| {
                    if let McpBinaryStatus::Available(path) = this.settings.mcp_binary() {
                        cx.write_to_clipboard(ClipboardItem::new_string(
                            build_claude_desktop_config_json(path),
                        ));
                        this.mcp_config_copied = true;
                        cx.notify();
                    }
                }));
            let config = div()
                .flex()
                .flex_wrap()
                .items_center()
                .gap(ui.metrics.space.s)
                .when(
                    matches!(self.settings.mcp_binary(), McpBinaryStatus::Missing(_)),
                    |body| {
                        body.child(ui.chip(
                            ChipTone::Critical,
                            formatter.text(Msg::SettingsMcpBinaryMissing),
                        ))
                    },
                )
                .child(copy)
                .into_any_element();
            let logs = ui
                .button_in_state(
                    "settings-mcp-logs",
                    Density::Standard,
                    ButtonContent::Label(formatter.text(Msg::SettingsAboutOpen)),
                    crate::app::widgets::ButtonStyle::Standard,
                    if matches!(self.settings.data_info(), DataInfoLoadState::Ready(_)) {
                        ControlState::Rest
                    } else {
                        ControlState::Disabled
                    },
                )
                .on_click(cx.listener(|this, _, _, _| {
                    if let DataInfoLoadState::Ready(info) = this.settings.data_info() {
                        open_folder(Path::new(&info.logs_path));
                    }
                }))
                .into_any_element();
            for (message, description, control) in [
                (
                    Msg::SettingsMcpPrivacyLabel,
                    Msg::SettingsMcpPrivacyDescription,
                    privacy,
                ),
                (
                    Msg::SettingsMcpWriteLabel,
                    Msg::SettingsMcpWriteDescription,
                    write_toggle,
                ),
                (
                    Msg::SettingsMcpConfigLabel,
                    Msg::SettingsMcpConfigDescription,
                    config,
                ),
                (
                    Msg::SettingsMcpLogsLabel,
                    Msg::SettingsMcpLogsDescription,
                    logs,
                ),
            ] {
                card = card.child(self.render_setting_row(
                    ui,
                    message,
                    formatter.text(description),
                    control,
                    RowLayout {
                        indent: RowIndent::Nested,
                        divider: RowDivider::Top,
                    },
                    cx,
                ));
            }
        }
        if let Some(error) = self.settings.mcp_error() {
            card = card.child(self.render_inline_error(ui, Msg::SettingsSaveFailed, error, cx));
        }
        card.into_any_element()
    }

    pub(super) fn render_mcp_privacy_dialog(
        &self,
        ui: &Widgets<'_>,
        cx: &Context<Self>,
    ) -> AnyElement {
        let formatter = self.context.env.read(cx).formatter;
        let cancel = ui
            .button(
                "settings-mcp-privacy-cancel",
                Density::Standard,
                ButtonContent::Label(formatter.text(Msg::SettingsCancel)),
            )
            .on_click(cx.listener(|this, _, _, cx| {
                this.cancel_mcp_privacy_state();
                cx.notify();
            }));
        let confirm = ui
            .accent_button(
                "settings-mcp-privacy-confirm",
                Density::Standard,
                ButtonContent::Label(formatter.text(Msg::SettingsMcpPrivacyConfirmAction)),
            )
            .on_click(cx.listener(|this, _, _, cx| {
                let effect = this.confirm_mcp_privacy_state();
                this.run_settings_effect(effect, cx);
                cx.notify();
            }));
        ui.dialog_smoke(ui.dialog(
            &formatter.text(Msg::SettingsMcpPrivacyConfirmTitle),
            div().child(formatter.text(Msg::SettingsMcpPrivacyConfirmBody)),
            [cancel, confirm],
        ))
        .on_any_mouse_down(|_, _, cx| cx.stop_propagation())
        .into_any_element()
    }

    pub(super) fn render_mcp_write_dialog(
        &self,
        ui: &Widgets<'_>,
        cx: &Context<Self>,
    ) -> AnyElement {
        let formatter = self.context.env.read(cx).formatter;
        let cancel = ui
            .button(
                "settings-mcp-write-cancel",
                Density::Standard,
                ButtonContent::Label(formatter.text(Msg::SettingsCancel)),
            )
            .on_click(cx.listener(|this, _, _, cx| {
                this.cancel_mcp_write_state();
                cx.notify();
            }));
        let confirm = ui
            .accent_button(
                "settings-mcp-write-confirm",
                Density::Standard,
                ButtonContent::Label(formatter.text(Msg::SettingsMcpWriteConfirmAction)),
            )
            .on_click(cx.listener(|this, _, _, cx| {
                let effect = this.confirm_mcp_write_state();
                this.run_settings_effect(effect, cx);
                cx.notify();
            }));
        ui.dialog_smoke(ui.dialog(
            &formatter.text(Msg::SettingsMcpWriteConfirmTitle),
            div().child(formatter.text(Msg::SettingsMcpWriteConfirmBody)),
            [cancel, confirm],
        ))
        .on_any_mouse_down(|_, _, cx| cx.stop_propagation())
        .into_any_element()
    }
}
