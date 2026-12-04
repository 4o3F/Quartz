use super::*;

impl SettingsScreen {
    pub(in crate::app::shell::pages::settings) fn render_browser_card(
        &self,
        ui: &Widgets<'_>,
        cx: &Context<Self>,
    ) -> AnyElement {
        match self.settings.browser_hosts() {
            BrowserHostsLoadState::Loading => {
                self.render_settings_loading_card(ui, BROWSER_SKELETON_ROW_COUNT)
            }
            BrowserHostsLoadState::Failed(error) => self.render_browser_failed_card(ui, error, cx),
            BrowserHostsLoadState::Ready(hosts) => self.render_browser_ready_card(ui, hosts, cx),
        }
    }

    pub(in crate::app::shell::pages::settings) fn render_browser_failed_card(
        &self,
        ui: &Widgets<'_>,
        error: &LoadDataError,
        cx: &Context<Self>,
    ) -> AnyElement {
        let shell = self.context.read(cx).clone();

        let space = &ui.metrics.space;
        let palette = ui.palette;
        ui.card()
            .flex()
            .flex_col()
            .w_full()
            .p(space.l)
            .gap(space.m)
            .child(
                div()
                    .flex()
                    .flex_row()
                    .flex_wrap()
                    .items_center()
                    .gap(space.m)
                    .child(ui.icon(
                        IconName::TriangleAlert,
                        Density::Standard,
                        palette.status_caution,
                    ))
                    .child(
                        div()
                            .flex_1()
                            .min_w(px(0.))
                            .flex()
                            .flex_col()
                            .gap(space.xxs)
                            .child(
                                div()
                                    .ramp(ui, Ramp::BodyStrong)
                                    .text_color(palette.text_primary)
                                    .child(
                                        shell.formatter.text(Msg::SettingsBrowserLoadFailedTitle),
                                    ),
                            )
                            .child(
                                div()
                                    .ramp(ui, Ramp::Body)
                                    .text_color(palette.text_secondary)
                                    .child(
                                        shell.formatter.text(Msg::SettingsBrowserLoadFailedMessage),
                                    ),
                            )
                            .child(
                                div()
                                    .ramp(ui, Ramp::Caption)
                                    .font(ui.mono_font())
                                    .text_color(palette.text_tertiary)
                                    .child(error.code().to_string()),
                            ),
                    )
                    .child(
                        ui.button(
                            "retry-browser-hosts",
                            Density::Standard,
                            ButtonContent::Label(shell.formatter.text(Msg::SettingsRetry)),
                        )
                        .on_click(cx.listener(|this, _, _, cx| this.retry_browser_hosts(cx))),
                    ),
            )
            .into_any_element()
    }

    pub(in crate::app::shell::pages::settings) fn render_browser_ready_card(
        &self,
        ui: &Widgets<'_>,
        hosts: &[wire::browser_hosts::BrowserHostEntry],
        cx: &Context<Self>,
    ) -> AnyElement {
        let shell = self.context.read(cx).clone();

        ui.card()
            .flex()
            .flex_col()
            .w_full()
            .overflow_hidden()
            .children(hosts.iter().enumerate().map(|(index, &entry)| {
                let presentation = browser_host_presentation(entry);
                let tone = match presentation.status {
                    BrowserHostDisplayStatus::Connected => ChipTone::Success,
                    BrowserHostDisplayStatus::NotConnected => ChipTone::Neutral,
                    BrowserHostDisplayStatus::NeedsRepair => ChipTone::Caution,
                    BrowserHostDisplayStatus::HostMissing => ChipTone::Critical,
                };
                ui.setting(
                    SettingOptions {
                        icon: Some(IconName::Globe),
                        title: &shell.formatter.text(browser_name_msg(presentation.browser)),
                        description: (presentation.status == BrowserHostDisplayStatus::NeedsRepair)
                            .then(|| shell.formatter.text(Msg::SettingsBrowserRepairCaption))
                            .as_deref(),
                        ..Default::default()
                    },
                    div()
                        .flex()
                        .items_center()
                        .gap(ui.metrics.space.s)
                        .child(
                            ui.chip(
                                tone,
                                shell
                                    .formatter
                                    .text(browser_status_msg(presentation.status)),
                            ),
                        )
                        .when(
                            presentation.status == BrowserHostDisplayStatus::NeedsRepair,
                            |actions| {
                                actions.child(
                                    ui.button_in_state(
                                        ("settings-browser-logs", index),
                                        Density::Compact,
                                        ButtonContent::Label(
                                            shell.formatter.text(Msg::SettingsBrowserViewLogs),
                                        ),
                                        crate::app::widgets::ButtonStyle::Link,
                                        if matches!(
                                            self.settings.data_info(),
                                            DataInfoLoadState::Ready(_)
                                        ) {
                                            ControlState::Rest
                                        } else {
                                            ControlState::Disabled
                                        },
                                    )
                                    .on_click(cx.listener(
                                        |this, _, _, _| {
                                            if let DataInfoLoadState::Ready(info) =
                                                this.settings.data_info()
                                            {
                                                open_folder(Path::new(&info.logs_path));
                                            }
                                        },
                                    )),
                                )
                            },
                        ),
                )
                .when(index > 0, |row| {
                    row.border_t(ui.metrics.layout.divider)
                        .border_color(ui.palette.stroke_divider)
                })
            }))
            .into_any_element()
    }

    pub(in crate::app::shell::pages::settings) fn render_about_card(
        &self,
        ui: &Widgets<'_>,
        cx: &Context<Self>,
    ) -> AnyElement {
        let shell = self.context.read(cx).clone();

        let space = &ui.metrics.space;
        let palette = ui.palette;
        let status_control: AnyElement = match self.settings.core_status() {
            CoreStatusLoadState::Loading => div()
                .ramp(ui, Ramp::Body)
                .text_color(palette.text_secondary)
                .child(shell.formatter.text(Msg::SettingsAboutStatusLoading))
                .into_any_element(),
            CoreStatusLoadState::Failed(error) => div()
                .flex()
                .flex_row()
                .flex_wrap()
                .items_center()
                .gap(space.s)
                .child(
                    div()
                        .ramp(ui, Ramp::Body)
                        .text_color(palette.status_critical)
                        .child(shell.formatter.text(Msg::SettingsAboutStatusFailed)),
                )
                .child(
                    div()
                        .ramp(ui, Ramp::Caption)
                        .font(ui.mono_font())
                        .text_color(palette.text_tertiary)
                        .child(error.code().to_string()),
                )
                .child(
                    ui.button(
                        "retry-core-status",
                        Density::Compact,
                        ButtonContent::Label(shell.formatter.text(Msg::SettingsRetry)),
                    )
                    .on_click(cx.listener(|this, _, _, cx| this.retry_core_status(cx))),
                )
                .into_any_element(),
            CoreStatusLoadState::Ready(status) => {
                let (tone, label) = if status.recording {
                    (ChipTone::Success, shell.formatter.text(Msg::LinkRecording))
                } else if let Some(reason) = status.stop_reason {
                    (
                        if reason == wire::status::StopReason::PersistenceFailed {
                            ChipTone::Critical
                        } else {
                            ChipTone::Neutral
                        },
                        shell.formatter.text(stop_reason_msg(reason)),
                    )
                } else {
                    (ChipTone::Neutral, shell.formatter.text(Msg::StopTitle))
                };
                ui.chip(tone, label).into_any_element()
            }
        };

        let version = match self.settings.core_status() {
            CoreStatusLoadState::Ready(status) => status.core_version.0.clone(),
            _ => shell.formatter.text(Msg::SettingsAboutUnknownCore),
        };
        let description = shell.formatter.text_with(
            Msg::SettingsAboutVersions,
            &[
                Arg::Value.with(env!("CARGO_PKG_VERSION")),
                Arg::Name.with(&version),
            ],
        );
        let mut card = ui
            .card()
            .flex()
            .flex_col()
            .w_full()
            .overflow_hidden()
            .child(ui.setting(
                SettingOptions {
                    icon: Some(IconName::Info),
                    title: "Quartz",
                    description: Some(&description),
                    ..Default::default()
                },
                status_control,
            ));
        if let DataInfoLoadState::Ready(info) = self.settings.data_info() {
            let copy = info.logs_path.clone();
            let open = info.logs_path.clone();
            card = card.child(
                ui.setting(
                    SettingOptions {
                        title: &shell.formatter.text(Msg::SettingsAboutLogsLabel),
                        description: Some(&info.logs_path),
                        mono_description: true,
                        ..Default::default()
                    },
                    div()
                        .flex()
                        .items_center()
                        .gap(space.s)
                        .child(
                            ui.subtle_button(
                                "settings-copy-logs-path",
                                Density::Compact,
                                ButtonContent::Icon(IconName::Copy),
                            )
                            .on_click(cx.listener(
                                move |_, _, _, cx| {
                                    cx.write_to_clipboard(ClipboardItem::new_string(copy.clone()))
                                },
                            )),
                        )
                        .child(
                            ui.button(
                                "settings-open-logs-folder",
                                Density::Compact,
                                ButtonContent::IconLabel(
                                    IconName::FolderOpen,
                                    shell.formatter.text(Msg::SettingsAboutOpen),
                                ),
                            )
                            .on_click(cx.listener(move |_, _, _, _| open_folder(Path::new(&open)))),
                        ),
                )
                .border_t(ui.metrics.layout.divider)
                .border_color(palette.stroke_divider),
            );
        } else {
            card = card.child(
                ui.setting(
                    SettingOptions {
                        title: &shell.formatter.text(Msg::SettingsAboutLogsLabel),
                        description: Some(&shell.formatter.text(Msg::SettingsDataLoadFailedTitle)),
                        ..Default::default()
                    },
                    ui.button(
                        "settings-about-retry-data",
                        Density::Compact,
                        ButtonContent::Label(shell.formatter.text(Msg::SettingsRetry)),
                    )
                    .on_click(cx.listener(|this, _, _, cx| this.retry_data_info(cx))),
                ),
            );
        }
        card.child(
            ui.setting(
                SettingOptions {
                    icon: Some(IconName::ShieldLock),
                    title: &shell.formatter.text(Msg::SettingsAboutLocalTitle),
                    description: Some(&shell.formatter.text(Msg::SettingsAboutLocalDescription)),
                    ..Default::default()
                },
                div(),
            )
            .border_t(ui.metrics.layout.divider)
            .border_color(palette.stroke_divider),
        )
        .child(
            ui.setting(
                SettingOptions {
                    title: &shell.formatter.text(Msg::SettingsAboutLicense),
                    description: Some("MIT / Apache-2.0"),
                    ..Default::default()
                },
                div(),
            )
            .border_t(ui.metrics.layout.divider)
            .border_color(palette.stroke_divider),
        )
        .into_any_element()
    }
}
