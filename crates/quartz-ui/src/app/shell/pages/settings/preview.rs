use crate::app::shell::preview::*;

impl crate::app::shell::pages::settings::SettingsScreen {
    pub(in crate::app::shell) fn configure_settings_preview(
        &mut self,
        resident: wire::settings::ResidentEnabled,
        first_day_of_week: wire::state::Weekday,
        autostart: wire::settings::AutostartEnabled,
        cx: &gpui_kit::App,
    ) {
        let shell_formatter = self.context.env.read(cx).formatter;

        let crate::model::SettingsEffect::LoadSettings { generation } = self.settings.open() else {
            unreachable!("opening SettingsPage emits LoadSettings");
        };
        let ui_language = if shell_formatter.language() == quartz_i18n::Language::SimplifiedChinese
        {
            wire::state::UiLanguage::SimplifiedChinese
        } else {
            wire::state::UiLanguage::English
        };
        let ui = wire::settings::UiSettings {
            resident: wire::settings::ResidentSettings { enabled: resident },
            prewarm: wire::settings::PrewarmSettings {
                enabled: wire::settings::PrewarmEnabled::Enabled,
                on_battery: wire::settings::PrewarmOnBattery::Blocked,
            },
            language: wire::settings::UiLanguageSetting::Auto,
            hour_cycle: wire::settings::HourCycleSetting::H24,
            first_day_of_week: wire::settings::FirstDayOfWeekSetting::Monday,
        };
        let system = wire::settings::EffectiveUiSettings {
            resident: wire::settings::ResidentSettings::default(),
            prewarm: wire::settings::PrewarmSettings::default(),
            ui_language,
            locale: Some(LocaleSettings {
                hour_cycle: wire::state::HourCycle::H24,
                first_day_of_week,
            }),
        };
        self.settings.apply_loaded(
            generation,
            Ok(wire::settings::SettingsResponse {
                mcp: Default::default(),
                selfreg: None,
                ui,
                effective: ui.resolve(system),
                autostart,
                title_retention: wire::settings::TitleRetention::Forever,
            }),
        );
        let crate::model::SettingsEffect::LoadDataInfo {
            generation: data_gen,
        } = self.settings.load_data_info()
        else {
            unreachable!("load_data_info emits LoadDataInfo");
        };
        self.settings
            .apply_data_info_loaded(data_gen, Ok(fixture_data_info_response()));
        let crate::model::SettingsEffect::LoadCoreStatus {
            generation: status_gen,
        } = self.settings.load_core_status()
        else {
            unreachable!("load_core_status emits LoadCoreStatus");
        };
        self.settings
            .apply_core_status_loaded(status_gen, Ok(fixture_core_status_response()));
        let crate::model::SettingsEffect::LoadBrowserHosts {
            generation: browser_gen,
        } = self.settings.load_browser_hosts()
        else {
            unreachable!("load_browser_hosts emits LoadBrowserHosts");
        };
        self.settings
            .apply_browser_hosts_loaded(browser_gen, Ok(fixture_browser_hosts_response()));
        self.settings_selects.mark_dirty();
    }
}

impl crate::app::shell::pages::settings::SettingsScreen {
    pub(in crate::app::shell) fn preview_setting_save(
        &mut self,
        state: PreviewState,
        first_day_of_week: wire::state::Weekday,
        cx: &mut Context<Self>,
    ) {
        self.configure_settings_preview(
            wire::settings::ResidentEnabled::Disabled,
            first_day_of_week,
            wire::settings::AutostartEnabled::Disabled,
            cx,
        );
        let effect = self
            .settings
            .change_general(crate::model::GeneralSettingChange::Autostart(
                wire::settings::AutostartEnabled::Enabled,
            ));
        if state == PreviewState::SettingsItemFailed
            && let crate::model::SettingsEffect::SaveSettings { generation, .. } = effect
        {
            self.settings.apply_saved(
                generation,
                Err(LoadDataError::from(
                    crate::request::RequestCoreError::Call {
                        source: quartz_pipe::CallCoreError::Protocol {
                            kind: quartz_protocol::ErrorKind::Internal,
                        },
                    },
                )),
            );
        }

        cx.notify();
    }
}

impl crate::app::shell::pages::settings::SettingsScreen {
    pub(in crate::app::shell) fn preview_title_retention(
        &mut self,
        first_day_of_week: wire::state::Weekday,
        settings_section: &mut SettingsPreviewSection,
        cx: &mut Context<Self>,
    ) {
        self.configure_settings_preview(
            wire::settings::ResidentEnabled::Disabled,
            first_day_of_week,
            wire::settings::AutostartEnabled::Enabled,
            cx,
        );
        let _ = self
            .settings
            .select_title_retention(wire::settings::TitleRetention::Days90);
        *settings_section = SettingsPreviewSection::Recording;

        cx.notify();
    }
}

impl crate::app::shell::pages::settings::SettingsScreen {
    pub(in crate::app::shell) fn preview_selfreg_settings(
        &mut self,
        state: PreviewState,
        first_day_of_week: wire::state::Weekday,
        window: &mut Window,
        settings_section: &mut SettingsPreviewSection,
        cx: &mut Context<Self>,
    ) {
        self.configure_settings_preview(
            wire::settings::ResidentEnabled::Disabled,
            first_day_of_week,
            wire::settings::AutostartEnabled::Enabled,
            cx,
        );
        *settings_section = SettingsPreviewSection::Selfreg;
        if state == PreviewState::SettingsHotkeyRecording {
            self.selfreg_settings.capture = Some(wire::settings::HotkeyAction::Start);
        }
        if state == PreviewState::SettingsHotkeyFailed
            && let Some(values) = &mut self.selfreg_settings.values
            && let Some(binding) = values.hotkeys.immediate
        {
            values
                .hotkey_status
                .push(wire::settings::HotkeyRegistration {
                    action: wire::settings::HotkeyAction::Immediate,
                    binding,
                    result: wire::settings::HotkeyRegistrationResult::Failed { code: 1409 },
                });
        }
        if state == PreviewState::SettingsAddSource {
            self.open_source_dialog(window, cx);
            self.configure_source_draft_preview(window, cx);
        }
        if state == PreviewState::SettingsSourceSecret
            && let Some(source) = self.selfreg_settings.sources.first()
        {
            self.selfreg_settings.dialog = crate::model::selfreg::settings::SourceDialog::Secret {
                source: source.id.clone(),
                secret: wire::selfreg::OneTimeSourceSecret(
                    "qz_sk_2_7f3a9c1e5b8d4f20a6e1c9b3d7f5a2e8".into(),
                ),
            };
        }

        cx.notify();
    }
}

impl crate::app::shell::pages::settings::SettingsScreen {
    pub(in crate::app::shell) fn preview_load_failure(&mut self, cx: &mut Context<Self>) {
        self.settings = fixture_settings_load_failed();

        cx.notify();
    }
}

impl crate::app::shell::pages::settings::SettingsScreen {
    pub(in crate::app::shell) fn preview_general(
        &mut self,
        first_day_of_week: wire::state::Weekday,
        cx: &mut Context<Self>,
    ) {
        self.configure_settings_preview(
            wire::settings::ResidentEnabled::Disabled,
            first_day_of_week,
            wire::settings::AutostartEnabled::Enabled,
            cx,
        );

        cx.notify();
    }
}

impl crate::app::shell::pages::settings::SettingsScreen {
    pub(in crate::app::shell) fn preview_resident_off(
        &mut self,
        first_day_of_week: wire::state::Weekday,
        cx: &mut Context<Self>,
    ) {
        self.configure_settings_preview(
            wire::settings::ResidentEnabled::Disabled,
            first_day_of_week,
            wire::settings::AutostartEnabled::Enabled,
            cx,
        );

        cx.notify();
    }
}

impl crate::app::shell::pages::settings::SettingsScreen {
    pub(in crate::app::shell) fn preview_data_range(
        &mut self,
        today: wire::topic::LocalDate,
        first_day_of_week: wire::state::Weekday,
        settings_section: &mut SettingsPreviewSection,
        cx: &mut Context<Self>,
    ) {
        self.configure_settings_preview(
            wire::settings::ResidentEnabled::Disabled,
            first_day_of_week,
            wire::settings::AutostartEnabled::Enabled,
            cx,
        );
        self.settings
            .set_delete_start(jiff::civil::date(2026, 11, 10), today);
        self.settings
            .set_delete_end(jiff::civil::date(2026, 11, 14), today);
        *settings_section = SettingsPreviewSection::Data;

        cx.notify();
    }
}

impl crate::app::shell::pages::settings::SettingsScreen {
    pub(in crate::app::shell) fn preview_delete_confirmation(
        &mut self,
        today: wire::topic::LocalDate,
        first_day_of_week: wire::state::Weekday,
        settings_section: &mut SettingsPreviewSection,
        cx: &mut Context<Self>,
    ) {
        self.configure_settings_preview(
            wire::settings::ResidentEnabled::Disabled,
            first_day_of_week,
            wire::settings::AutostartEnabled::Enabled,
            cx,
        );
        let delete_start = jiff::civil::date(2026, 11, 10);
        let delete_end = jiff::civil::date(2026, 11, 14);
        self.settings.set_delete_start(delete_start, today);
        self.settings.set_delete_end(delete_end, today);
        self.settings.request_delete_range(today);
        *settings_section = SettingsPreviewSection::Data;

        cx.notify();
    }
}

impl crate::app::shell::pages::settings::SettingsScreen {
    pub(in crate::app::shell) fn preview_browser(
        &mut self,
        first_day_of_week: wire::state::Weekday,
        settings_section: &mut SettingsPreviewSection,
        cx: &mut Context<Self>,
    ) {
        self.configure_settings_preview(
            wire::settings::ResidentEnabled::Disabled,
            first_day_of_week,
            wire::settings::AutostartEnabled::Enabled,
            cx,
        );
        *settings_section = SettingsPreviewSection::Browser;

        cx.notify();
    }
}

impl crate::app::shell::pages::settings::SettingsScreen {
    pub(in crate::app::shell) fn preview_about(
        &mut self,
        first_day_of_week: wire::state::Weekday,
        settings_section: &mut SettingsPreviewSection,
        cx: &mut Context<Self>,
    ) {
        self.configure_settings_preview(
            wire::settings::ResidentEnabled::Disabled,
            first_day_of_week,
            wire::settings::AutostartEnabled::Enabled,
            cx,
        );
        *settings_section = SettingsPreviewSection::About;

        cx.notify();
    }
}

impl crate::app::shell::pages::settings::SettingsScreen {
    pub(in crate::app::shell) fn prepare_preview(
        &mut self,
        state: PreviewState,
        settings_section: &mut SettingsPreviewSection,
        preview_scroll: Option<gpui_kit::ScrollHandle>,
        cx: &mut Context<Self>,
    ) {
        self.settings_active_group = match *settings_section {
            SettingsPreviewSection::All => 0,
            SettingsPreviewSection::Recording => 1,
            SettingsPreviewSection::Selfreg => 2,
            SettingsPreviewSection::Data => 3,
            SettingsPreviewSection::Browser => 4,
            SettingsPreviewSection::Mcp => 5,
            SettingsPreviewSection::About => 6,
        };
        self.settings_scroll_target = match *settings_section {
            SettingsPreviewSection::All | SettingsPreviewSection::Recording => None,
            _ => Some(self.settings_active_group),
        };
        self.time_zone = Some(jiff::tz::TimeZone::UTC);
        self.settings.truncate_backup_rows(2);
        if state == PreviewState::SettingsItemFailed {
            self.settings.set_general_error_message(
                crate::format::preview::Msg::SettingsAutostartFailed.into(),
            );
        }
        self.preview_scroll = preview_scroll;
        cx.notify();
    }
}

impl crate::app::shell::pages::settings::SettingsScreen {
    pub(in crate::app::shell) fn preview_selfreg_catalog(
        &mut self,
        settings: crate::model::selfreg::settings::SelfregSettingsCard,
        cx: &mut Context<Self>,
    ) {
        self.selfreg_settings = settings;
        cx.notify();
    }
}

impl crate::app::shell::pages::settings::SettingsScreen {
    pub(in crate::app::shell) fn preview_mcp(
        &mut self,
        state: PreviewState,
        first_day_of_week: wire::state::Weekday,
        settings_section: &mut SettingsPreviewSection,
        cx: &mut Context<Self>,
    ) {
        use crate::model::{McpBinaryStatus, SettingsEffect};
        use quartz_types::McpPrivacy;

        self.configure_settings_preview(
            wire::settings::ResidentEnabled::Disabled,
            first_day_of_week,
            wire::settings::AutostartEnabled::Enabled,
            cx,
        );
        let values = *self.settings.values().expect("preview settings loaded");
        let SettingsEffect::LoadSettings { generation } = self.settings.open() else {
            unreachable!("opening settings emits LoadSettings");
        };
        let missing = state == PreviewState::SettingsMcpMissing;
        self.settings.apply_loaded(
            generation,
            Ok(wire::settings::SettingsResponse {
                mcp: wire::settings::McpSettings {
                    enabled: true,
                    privacy: if missing {
                        McpPrivacy::Detailed
                    } else {
                        McpPrivacy::Aggregate
                    },
                    allow_write: false,
                },
                selfreg: None,
                autostart: values.autostart,
                title_retention: values.title_retention,
                ui: values.ui,
                effective: values.effective,
            }),
        );
        let path = r"C:\Program Files\Quartz\quartz-mcp.exe".to_owned();
        self.settings.set_mcp_binary(if missing {
            McpBinaryStatus::Missing(path)
        } else {
            McpBinaryStatus::Available(path)
        });
        if state == PreviewState::SettingsMcpPrivacyConfirm {
            let _ = self.settings.select_mcp_privacy(McpPrivacy::Detailed);
        }
        if state == PreviewState::SettingsMcpWriteConfirm {
            let _ = self.settings.change_mcp_write(true);
        }
        self.mcp_config_copied = false;
        self.settings_selects.mark_dirty();
        *settings_section = SettingsPreviewSection::Mcp;
        cx.notify();
    }
}
