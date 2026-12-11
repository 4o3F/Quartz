use super::*;
use crate::request::RequestCoreError;
use jiff::civil::date;

fn sample_response(
    resident: wire::settings::ResidentEnabled,
    prewarm_enabled: wire::settings::PrewarmEnabled,
    prewarm_on_battery: wire::settings::PrewarmOnBattery,
) -> wire::settings::SettingsResponse {
    let ui = wire::settings::UiSettings {
        resident: wire::settings::ResidentSettings { enabled: resident },
        prewarm: wire::settings::PrewarmSettings {
            enabled: prewarm_enabled,
            on_battery: prewarm_on_battery,
        },
        language: wire::settings::UiLanguageSetting::Auto,
        hour_cycle: wire::settings::HourCycleSetting::Auto,
        first_day_of_week: wire::settings::FirstDayOfWeekSetting::Auto,
    };
    let system = wire::settings::EffectiveUiSettings {
        resident: wire::settings::ResidentSettings::default(),
        prewarm: wire::settings::PrewarmSettings::default(),
        ui_language: wire::state::UiLanguage::SimplifiedChinese,
        locale: Some(wire::state::LocaleSettings {
            hour_cycle: wire::state::HourCycle::H24,
            first_day_of_week: wire::state::Weekday::Monday,
        }),
    };
    wire::settings::SettingsResponse {
        mcp: Default::default(),
        selfreg: None,
        ui,
        effective: ui.resolve(system),
        autostart: wire::settings::AutostartEnabled::Disabled,
        title_retention: wire::settings::TitleRetention::Forever,
    }
}

fn ready_page() -> SettingsPage {
    let mut page = SettingsPage::new();
    let SettingsEffect::LoadSettings { generation } = page.open() else {
        panic!("opening settings emits LoadSettings");
    };
    page.apply_loaded(
        generation,
        Ok(sample_response(
            wire::settings::ResidentEnabled::Enabled,
            wire::settings::PrewarmEnabled::Enabled,
            wire::settings::PrewarmOnBattery::Blocked,
        )),
    );
    page
}

#[test]
fn prewarm_rows_appear_only_when_resident_is_disabled_and_battery_only_when_prewarm_is_enabled() {
    let resident_on = SettingsValues::from(sample_response(
        wire::settings::ResidentEnabled::Enabled,
        wire::settings::PrewarmEnabled::Enabled,
        wire::settings::PrewarmOnBattery::Allowed,
    ));
    assert_eq!(resident_on.prewarm_visibility(), RowVisibility::Hidden);
    assert_eq!(
        resident_on.prewarm_on_battery_visibility(),
        RowVisibility::Hidden
    );

    let resident_off_prewarm_on = SettingsValues::from(sample_response(
        wire::settings::ResidentEnabled::Disabled,
        wire::settings::PrewarmEnabled::Enabled,
        wire::settings::PrewarmOnBattery::Blocked,
    ));
    assert_eq!(
        resident_off_prewarm_on.prewarm_visibility(),
        RowVisibility::Visible
    );
    assert_eq!(
        resident_off_prewarm_on.prewarm_on_battery_visibility(),
        RowVisibility::Visible
    );

    let resident_off_prewarm_off = SettingsValues::from(sample_response(
        wire::settings::ResidentEnabled::Disabled,
        wire::settings::PrewarmEnabled::Disabled,
        wire::settings::PrewarmOnBattery::Allowed,
    ));
    assert_eq!(
        resident_off_prewarm_off.prewarm_visibility(),
        RowVisibility::Visible
    );
    assert_eq!(
        resident_off_prewarm_off.prewarm_on_battery_visibility(),
        RowVisibility::Hidden
    );
}

#[test]
fn failed_settings_set_reverts_displayed_value_and_records_inline_error() {
    let mut page = ready_page();
    let SettingsEffect::SaveSettings {
        request,
        generation: save_gen,
    } = page.change_general(GeneralSettingChange::Autostart(
        wire::settings::AutostartEnabled::Enabled,
    ))
    else {
        panic!("toggling autostart emits SaveSettings");
    };
    assert_eq!(
        request,
        wire::settings::SettingsSetRequest {
            autostart: Some(wire::settings::AutostartEnabled::Enabled),
            ..Default::default()
        }
    );
    assert_eq!(
        page.values().expect("optimistic values").autostart,
        wire::settings::AutostartEnabled::Enabled
    );
    assert_eq!(page.save_activity(), SaveActivity::Saving);
    assert_eq!(
        page.general_change(),
        Some(GeneralSettingChange::Autostart(
            wire::settings::AutostartEnabled::Enabled
        ))
    );
    assert!(!page.saving_retention());

    page.apply_saved(
        save_gen,
        Err(LoadDataError::from(RequestCoreError::Disconnected)),
    );
    assert_eq!(page.save_activity(), SaveActivity::Idle);
    assert_eq!(
        page.values().expect("reverted values").autostart,
        wire::settings::AutostartEnabled::Disabled
    );
    assert!(page.general_error().is_some());
}

#[test]
fn settings_open_loads_and_one_field_set_applies_committed_response() {
    let mut page = SettingsPage::new();
    assert!(matches!(page.state(), SettingsLoadState::Loading));
    let SettingsEffect::LoadSettings { generation } = page.open() else {
        panic!("open emits LoadSettings");
    };
    page.apply_loaded(
        generation,
        Err(LoadDataError::from(RequestCoreError::Disconnected)),
    );
    assert!(matches!(page.state(), SettingsLoadState::Failed(_)));

    let SettingsEffect::LoadSettings { generation } = page.open() else {
        panic!("retry open emits LoadSettings");
    };
    assert!(matches!(page.state(), SettingsLoadState::Loading));
    let initial = sample_response(
        wire::settings::ResidentEnabled::Enabled,
        wire::settings::PrewarmEnabled::Enabled,
        wire::settings::PrewarmOnBattery::Blocked,
    );
    page.apply_loaded(generation, Ok(initial.clone()));
    assert!(matches!(page.state(), SettingsLoadState::Ready(_)));

    assert_eq!(
        page.change_general(GeneralSettingChange::Resident(
            wire::settings::ResidentEnabled::Enabled,
        )),
        SettingsEffect::None
    );

    let SettingsEffect::SaveSettings {
        request,
        generation: save_gen,
    } = page.change_general(GeneralSettingChange::Language(
        wire::settings::UiLanguageSetting::En,
    ))
    else {
        panic!("changing language emits SaveSettings");
    };
    assert_eq!(
        request,
        wire::settings::SettingsSetRequest {
            language: Some(wire::settings::UiLanguageSetting::En),
            ..Default::default()
        }
    );

    let mut committed = initial;
    committed.ui.language = wire::settings::UiLanguageSetting::En;
    committed.effective.ui_language = wire::state::UiLanguage::English;
    page.apply_saved(save_gen, Ok(committed));

    assert_eq!(page.save_activity(), SaveActivity::Idle);
    assert!(page.general_error().is_none());
    assert_eq!(
        page.values().expect("committed values").ui.language,
        wire::settings::UiLanguageSetting::En
    );
}

#[test]
fn shortening_title_retention_requires_confirmation_and_failure_reverts_with_recording_error() {
    let mut page = ready_page();
    assert_eq!(
        page.select_title_retention(wire::settings::TitleRetention::Days90),
        SettingsEffect::None
    );
    assert_eq!(
        page.retention_confirm(),
        RetentionConfirm::Pending {
            target: wire::settings::TitleRetention::Days90
        }
    );
    assert_eq!(
        page.displayed_title_retention(),
        Some(wire::settings::TitleRetention::Days90)
    );
    assert_eq!(
        page.values()
            .expect("unchanged before confirm")
            .title_retention,
        wire::settings::TitleRetention::Forever
    );

    page.cancel_title_retention();
    assert_eq!(page.retention_confirm(), RetentionConfirm::None);
    assert_eq!(
        page.displayed_title_retention(),
        Some(wire::settings::TitleRetention::Forever)
    );

    assert_eq!(
        page.select_title_retention(wire::settings::TitleRetention::Days30),
        SettingsEffect::None
    );
    let SettingsEffect::SaveSettings {
        request,
        generation,
    } = page.confirm_title_retention()
    else {
        panic!("confirming shorter retention emits SaveSettings");
    };
    assert_eq!(
        request,
        wire::settings::SettingsSetRequest {
            title_retention: Some(wire::settings::TitleRetention::Days30),
            ..Default::default()
        }
    );
    assert_eq!(page.retention_confirm(), RetentionConfirm::None);

    page.apply_saved(
        generation,
        Err(LoadDataError::from(RequestCoreError::Timeout)),
    );
    assert_eq!(
        page.values().expect("reverted retention").title_retention,
        wire::settings::TitleRetention::Forever
    );
    assert!(page.recording_error().is_some());
    assert!(page.general_error().is_none());

    // Lengthening from 30d to 365d sends immediately without confirmation.
    let mut committed = sample_response(
        wire::settings::ResidentEnabled::Enabled,
        wire::settings::PrewarmEnabled::Enabled,
        wire::settings::PrewarmOnBattery::Blocked,
    );
    committed.title_retention = wire::settings::TitleRetention::Days30;
    let SettingsEffect::LoadSettings { generation: load } = page.open() else {
        panic!("reload");
    };
    page.apply_loaded(load, Ok(committed));
    let SettingsEffect::SaveSettings { request, .. } =
        page.select_title_retention(wire::settings::TitleRetention::Days365)
    else {
        panic!("lengthening retention sends immediately");
    };
    assert_eq!(
        request,
        wire::settings::SettingsSetRequest {
            title_retention: Some(wire::settings::TitleRetention::Days365),
            ..Default::default()
        }
    );
}

#[test]
fn inclusive_date_range_converts_to_half_open_and_caps_at_yesterday() {
    let today = date(2026, 11, 27);
    let yesterday = date(2026, 11, 26);
    assert_eq!(max_deletable_date(today), Some(yesterday));

    let single_day =
        build_delete_range_request(yesterday, yesterday, today).expect("single finished day");
    assert_eq!(single_day.days, 1);
    assert_eq!(
        single_day.request,
        wire::data::DataDeleteRangeRequest {
            start_date: yesterday,
            end_date: today,
        }
    );

    let multi_day =
        build_delete_range_request(date(2026, 11, 20), yesterday, today).expect("multi-day range");
    assert_eq!(multi_day.days, 7);
    assert_eq!(
        multi_day.request,
        wire::data::DataDeleteRangeRequest {
            start_date: date(2026, 11, 20),
            end_date: today,
        }
    );

    assert_eq!(
        build_delete_range_request(date(2026, 11, 20), today, today),
        Err(ValidateDeleteRangeError::EndAfterYesterday)
    );
    assert_eq!(
        build_delete_range_request(yesterday, date(2026, 11, 20), today),
        Err(ValidateDeleteRangeError::EndBeforeStart)
    );
    assert_eq!(
        build_delete_range_request(date(2025, 11, 20), yesterday, today),
        Err(ValidateDeleteRangeError::ExceedsMaxSpan)
    );

    let mut page = ready_page();
    page.set_delete_start(date(2026, 11, 20), today);
    page.set_delete_end(date(2026, 11, 30), today);
    assert_eq!(page.delete_start(), Some(date(2026, 11, 20)));
    assert_eq!(page.delete_end(), Some(yesterday));
}

#[test]
fn date_range_deletion_requires_confirmation_and_refreshes_info_after_success() {
    let today = date(2026, 11, 27);
    let mut page = ready_page();
    page.set_delete_start(date(2026, 11, 20), today);
    page.set_delete_end(date(2026, 11, 22), today);

    // Confirming before opening inline confirmation is a no-op.
    assert_eq!(page.confirm_delete_range(today), SettingsEffect::None);

    page.request_delete_range(today);
    assert!(matches!(
        page.delete_confirm(),
        DeleteRangeConfirm::Pending(range) if range.days == 3
    ));

    page.cancel_delete_range();
    assert_eq!(page.delete_confirm(), DeleteRangeConfirm::None);

    page.request_delete_range(today);
    let SettingsEffect::DeleteRange {
        request,
        generation,
    } = page.confirm_delete_range(today)
    else {
        panic!("confirmed delete emits DeleteRange");
    };
    assert_eq!(
        request,
        wire::data::DataDeleteRangeRequest {
            start_date: date(2026, 11, 20),
            end_date: date(2026, 11, 23),
        }
    );
    assert_eq!(page.data_operation(), DataOperation::Deleting);

    let follow_up = page.apply_delete_finished(
        generation,
        Ok(wire::data::DataDeleteRangeResponse {
            deleted_ms: 5_400_000,
            versions: wire::query::QueryVersions("v1".into()),
        }),
    );
    assert!(matches!(follow_up, SettingsEffect::LoadDataInfo { .. }));
    assert_eq!(page.data_operation(), DataOperation::Idle);
    assert!(matches!(
        page.delete_notice(),
        DeleteNotice::Succeeded {
            deleted_ms: 5_400_000
        }
    ));
}

#[test]
fn busy_data_operation_blocks_double_submit_until_completion() {
    let today = date(2026, 11, 27);
    let mut page = ready_page();
    page.set_delete_start(date(2026, 11, 20), today);
    page.set_delete_end(date(2026, 11, 21), today);

    let SettingsEffect::Compact { generation } = page.start_compact() else {
        panic!("start_compact emits Compact");
    };
    assert_eq!(page.data_operation(), DataOperation::Compacting);
    assert_eq!(page.start_compact(), SettingsEffect::None);
    assert_eq!(page.start_backup(), SettingsEffect::None);
    page.request_delete_range(today);
    assert_eq!(page.delete_confirm(), DeleteRangeConfirm::None);

    let follow_up = page.apply_compact_finished(
        generation,
        Ok(wire::data::DataCompactResponse {
            before_bytes: 20_000_000,
            after_bytes: 12_000_000,
        }),
    );
    assert!(matches!(follow_up, SettingsEffect::LoadDataInfo { .. }));
    assert_eq!(page.data_operation(), DataOperation::Idle);
    assert!(matches!(
        page.compact_notice(),
        CompactNotice::Succeeded(wire::data::DataCompactResponse {
            before_bytes: 20_000_000,
            after_bytes: 12_000_000,
        })
    ));

    let SettingsEffect::Backup {
        generation: backup_gen,
    } = page.start_backup()
    else {
        panic!("start_backup emits Backup once idle");
    };
    assert_eq!(page.start_backup(), SettingsEffect::None);
    assert_eq!(
        page.apply_backup_finished(
            backup_gen,
            Err(LoadDataError::from(RequestCoreError::Timeout)),
        ),
        SettingsEffect::None
    );
    assert_eq!(page.data_operation(), DataOperation::Idle);
    assert!(page.backup_error().is_some());
}

#[test]
fn backup_list_orders_newest_first_and_truncates_to_five_entries() {
    let entries: Vec<wire::data::BackupEntry> = [300, 100, 600, 400, 700, 200, 500]
        .into_iter()
        .map(|ts| wire::data::BackupEntry {
            file_name: format!("manual-{ts}.db"),
            bytes: 1024,
            created_utc_ms: ts,
            kind: wire::data::BackupKind::Manual,
        })
        .collect();

    let mut page = ready_page();
    let SettingsEffect::LoadDataInfo { generation } = page.load_data_info() else {
        panic!("load_data_info emits LoadDataInfo");
    };
    page.apply_data_info_loaded(
        generation,
        Ok(wire::data::DataInfoResponse {
            database_path: r"C:\Quartz\quartz.db".into(),
            database_bytes: 4096,
            logs_path: r"C:\Quartz\logs".into(),
            backups_path: r"C:\Quartz\backups".into(),
            backups: entries,
        }),
    );
    let DataInfoLoadState::Ready(info) = page.data_info() else {
        panic!("data info ready");
    };
    assert_eq!(info.backups.len(), MAX_VISIBLE_BACKUPS);
    let timestamps: Vec<i64> = info.backups.iter().map(|b| b.created_utc_ms).collect();
    assert_eq!(timestamps, vec![700, 600, 500, 400, 300]);
}

#[test]
fn core_status_load_and_live_recording_sync_keep_about_state_current() {
    let mut page = ready_page();
    let SettingsEffect::LoadCoreStatus { generation } = page.load_core_status() else {
        panic!("load_core_status emits LoadCoreStatus");
    };
    page.apply_core_status_loaded(
        generation,
        Ok(wire::status::CoreStatusResponse {
            recording: true,
            stop_reason: None,
            database: wire::status::DatabaseState::Ok,
            browser_streams: Vec::new(),
            instance_id: wire::InstanceId("inst".into()),
            core_version: wire::CoreVersion("0.2.0".into()),
        }),
    );
    page.sync_recording_state(false, Some(wire::status::StopReason::Paused));
    let CoreStatusLoadState::Ready(status) = page.core_status() else {
        panic!("core status ready");
    };
    assert!(!status.recording);
    assert_eq!(status.stop_reason, Some(wire::status::StopReason::Paused));
    assert_eq!(status.core_version.0, "0.2.0");

    let today = date(2026, 11, 27);
    page.set_delete_start(date(2026, 11, 25), today);
    page.set_delete_end(date(2026, 11, 26), today);
    page.request_delete_range(today);
    assert!(matches!(
        page.delete_confirm(),
        DeleteRangeConfirm::Pending(_)
    ));
    page.on_logical_date_changed(date(2026, 11, 26));
    assert_eq!(page.delete_confirm(), DeleteRangeConfirm::None);
}

#[test]
fn browser_host_presentation_maps_status_for_every_state() {
    assert_eq!(
        browser_host_presentation(wire::browser_hosts::BrowserHostEntry {
            browser: wire::browser::BrowserKind::Chrome,
            registration: wire::browser_hosts::BrowserHostRegistration::Registered,
            connected: wire::browser_hosts::BrowserHostConnection::Connected,
        }),
        BrowserHostPresentation {
            browser: wire::browser::BrowserKind::Chrome,
            status: BrowserHostDisplayStatus::Connected,
        }
    );
    assert_eq!(
        browser_host_presentation(wire::browser_hosts::BrowserHostEntry {
            browser: wire::browser::BrowserKind::Edge,
            registration: wire::browser_hosts::BrowserHostRegistration::Registered,
            connected: wire::browser_hosts::BrowserHostConnection::Disconnected,
        }),
        BrowserHostPresentation {
            browser: wire::browser::BrowserKind::Edge,
            status: BrowserHostDisplayStatus::NotConnected,
        }
    );
    assert_eq!(
        browser_host_presentation(wire::browser_hosts::BrowserHostEntry {
            browser: wire::browser::BrowserKind::Firefox,
            registration: wire::browser_hosts::BrowserHostRegistration::NeedsRepair,
            connected: wire::browser_hosts::BrowserHostConnection::Disconnected,
        }),
        BrowserHostPresentation {
            browser: wire::browser::BrowserKind::Firefox,
            status: BrowserHostDisplayStatus::NeedsRepair,
        }
    );
    assert_eq!(
        browser_host_presentation(wire::browser_hosts::BrowserHostEntry {
            browser: wire::browser::BrowserKind::Firefox,
            registration: wire::browser_hosts::BrowserHostRegistration::HostMissing,
            connected: wire::browser_hosts::BrowserHostConnection::Disconnected,
        }),
        BrowserHostPresentation {
            browser: wire::browser::BrowserKind::Firefox,
            status: BrowserHostDisplayStatus::HostMissing,
        }
    );
}

#[test]
fn browser_hosts_load_handles_failure_stale_generation_and_live_stream_sync() {
    let mut page = ready_page();
    assert!(matches!(
        page.browser_hosts(),
        BrowserHostsLoadState::Loading
    ));

    let SettingsEffect::LoadBrowserHosts {
        generation: first_gen,
    } = page.load_browser_hosts()
    else {
        panic!("load_browser_hosts emits LoadBrowserHosts");
    };
    page.apply_browser_hosts_loaded(
        first_gen,
        Err(LoadDataError::from(RequestCoreError::Timeout)),
    );
    assert!(matches!(
        page.browser_hosts(),
        BrowserHostsLoadState::Failed(_)
    ));

    let SettingsEffect::LoadBrowserHosts {
        generation: second_gen,
    } = page.load_browser_hosts()
    else {
        panic!("retry load_browser_hosts emits LoadBrowserHosts");
    };
    // Stale reply from first_gen is ignored.
    page.apply_browser_hosts_loaded(
        first_gen,
        Ok(wire::browser_hosts::BrowserHostsStatusResponse { hosts: Vec::new() }),
    );
    assert!(matches!(
        page.browser_hosts(),
        BrowserHostsLoadState::Loading
    ));

    page.apply_browser_hosts_loaded(
        second_gen,
        Ok(wire::browser_hosts::BrowserHostsStatusResponse {
            hosts: vec![
                wire::browser_hosts::BrowserHostEntry {
                    browser: wire::browser::BrowserKind::Chrome,
                    registration: wire::browser_hosts::BrowserHostRegistration::Registered,
                    connected: wire::browser_hosts::BrowserHostConnection::Connected,
                },
                wire::browser_hosts::BrowserHostEntry {
                    browser: wire::browser::BrowserKind::Edge,
                    registration: wire::browser_hosts::BrowserHostRegistration::Registered,
                    connected: wire::browser_hosts::BrowserHostConnection::Disconnected,
                },
                wire::browser_hosts::BrowserHostEntry {
                    browser: wire::browser::BrowserKind::Firefox,
                    registration: wire::browser_hosts::BrowserHostRegistration::NeedsRepair,
                    connected: wire::browser_hosts::BrowserHostConnection::Disconnected,
                },
            ],
        }),
    );

    // Live browser stream updates flip Edge to Connected and Chrome to NotConnected,
    // while keeping Firefox in NeedsRepair.
    page.sync_browser_streams(&[wire::status::BrowserStream {
        browser_stream: wire::status::BrowserStreamId("edge-profile-1".into()),
        browser: wire::browser::BrowserKind::Edge,
    }]);
    let BrowserHostsLoadState::Ready(hosts) = page.browser_hosts() else {
        panic!("browser hosts ready");
    };
    assert_eq!(
        browser_host_presentation(*hosts.first().expect("chrome listed first")).status,
        BrowserHostDisplayStatus::NotConnected
    );
    assert_eq!(
        browser_host_presentation(*hosts.get(1).expect("edge listed second")).status,
        BrowserHostDisplayStatus::Connected
    );
    assert_eq!(
        browser_host_presentation(*hosts.get(2).expect("firefox listed third")).status,
        BrowserHostDisplayStatus::NeedsRepair
    );
}

#[test]
fn mcp_toggle_is_optimistic_and_failure_restores_hidden_subrows() {
    let mut page = ready_page();
    assert_eq!(
        page.values().expect("loaded").mcp_subrows_visibility(),
        RowVisibility::Hidden
    );
    let SettingsEffect::SaveSettings {
        request,
        generation,
    } = page.change_mcp_enabled(true)
    else {
        panic!("enabling MCP saves settings");
    };
    assert_eq!(
        request,
        wire::settings::SettingsSetRequest {
            mcp: Some(wire::settings::McpUpdate {
                enabled: Some(true),
                privacy: None,
                allow_write: None,
            }),
            ..Default::default()
        }
    );
    assert_eq!(
        page.values().expect("optimistic").mcp_subrows_visibility(),
        RowVisibility::Visible
    );
    assert!(page.saving_mcp());
    page.apply_saved(
        generation.next(),
        Err(LoadDataError::from(RequestCoreError::Disconnected)),
    );
    assert!(page.saving_mcp());
    assert!(page.mcp_error().is_none());
    page.apply_saved(
        generation,
        Err(LoadDataError::from(RequestCoreError::Disconnected)),
    );
    assert_eq!(page.save_activity(), SaveActivity::Idle);
    assert_eq!(
        page.values().expect("rolled back").mcp_subrows_visibility(),
        RowVisibility::Hidden
    );
    assert!(page.mcp_error().is_some());
}

fn mcp_ready_page(privacy: quartz_types::McpPrivacy) -> SettingsPage {
    let mut page = SettingsPage::new();
    let SettingsEffect::LoadSettings { generation } = page.open() else {
        panic!("opening loads settings");
    };
    let mut response = sample_response(
        wire::settings::ResidentEnabled::Enabled,
        wire::settings::PrewarmEnabled::Enabled,
        wire::settings::PrewarmOnBattery::Blocked,
    );
    response.mcp = wire::settings::McpSettings {
        enabled: true,
        privacy,
        allow_write: false,
    };
    page.apply_loaded(generation, Ok(response));
    page
}

#[test]
fn mcp_enabled_save_marks_only_toggle_busy() {
    for enabled in [false, true] {
        let mut page = if enabled {
            ready_page()
        } else {
            mcp_ready_page(quartz_types::McpPrivacy::Aggregate)
        };
        let SettingsEffect::SaveSettings { generation, .. } = page.change_mcp_enabled(enabled)
        else {
            panic!("toggling MCP saves settings");
        };
        assert!(page.saving_mcp_enabled());
        assert!(!page.saving_mcp_privacy());
        page.apply_saved(
            generation,
            Err(LoadDataError::from(RequestCoreError::Disconnected)),
        );
        assert!(!page.saving_mcp_enabled());
        assert!(!page.saving_mcp_privacy());
    }
}

#[test]
fn mcp_privacy_save_marks_only_privacy_busy() {
    use quartz_types::McpPrivacy;
    for current in [McpPrivacy::Aggregate, McpPrivacy::Detailed] {
        let mut page = mcp_ready_page(current);
        let target = match current {
            McpPrivacy::Aggregate => McpPrivacy::Detailed,
            McpPrivacy::Detailed => McpPrivacy::Aggregate,
        };
        let selection = page.select_mcp_privacy(target);
        let effect = if target == McpPrivacy::Detailed {
            assert_eq!(selection, SettingsEffect::None);
            assert!(!page.saving_mcp_enabled());
            assert!(!page.saving_mcp_privacy());
            page.confirm_mcp_privacy()
        } else {
            selection
        };
        let SettingsEffect::SaveSettings { generation, .. } = effect else {
            panic!("changing privacy saves settings");
        };
        assert!(!page.saving_mcp_enabled());
        assert!(page.saving_mcp_privacy());
        let response = wire::settings::SettingsResponse {
            mcp: wire::settings::McpSettings {
                enabled: true,
                privacy: target,
                allow_write: false,
            },
            ..sample_response(
                wire::settings::ResidentEnabled::Enabled,
                wire::settings::PrewarmEnabled::Enabled,
                wire::settings::PrewarmOnBattery::Blocked,
            )
        };
        page.apply_saved(generation, Ok(response));
        assert!(!page.saving_mcp_enabled());
        assert!(!page.saving_mcp_privacy());
    }
}

#[test]
fn mcp_privacy_upgrade_requires_confirmation_and_cancel_restores_selection() {
    use quartz_types::McpPrivacy;
    let mut page = mcp_ready_page(McpPrivacy::Aggregate);
    assert_eq!(
        page.select_mcp_privacy(McpPrivacy::Detailed),
        SettingsEffect::None
    );
    assert_eq!(page.mcp_privacy_confirm(), McpPrivacyConfirm::Pending);
    assert_eq!(page.displayed_mcp_privacy(), Some(McpPrivacy::Detailed));
    assert_eq!(
        page.values().expect("saved value").mcp.privacy,
        McpPrivacy::Aggregate
    );
    assert_eq!(page.save_activity(), SaveActivity::Idle);
    page.cancel_mcp_privacy();
    assert_eq!(page.mcp_privacy_confirm(), McpPrivacyConfirm::None);
    assert_eq!(page.displayed_mcp_privacy(), Some(McpPrivacy::Aggregate));
    assert_eq!(page.confirm_mcp_privacy(), SettingsEffect::None);
    assert_eq!(
        page.select_mcp_privacy(McpPrivacy::Detailed),
        SettingsEffect::None
    );
    let SettingsEffect::SaveSettings {
        request,
        generation,
    } = page.confirm_mcp_privacy()
    else {
        panic!("confirmation saves privacy");
    };
    assert_eq!(
        request,
        wire::settings::SettingsSetRequest {
            mcp: Some(wire::settings::McpUpdate {
                enabled: None,
                privacy: Some(McpPrivacy::Detailed),
                allow_write: None,
            }),
            ..Default::default()
        }
    );
    assert_eq!(page.mcp_privacy_confirm(), McpPrivacyConfirm::None);
    assert_eq!(page.displayed_mcp_privacy(), Some(McpPrivacy::Detailed));
    page.apply_saved(
        generation,
        Err(LoadDataError::from(RequestCoreError::Disconnected)),
    );
    assert_eq!(page.displayed_mcp_privacy(), Some(McpPrivacy::Aggregate));
    assert!(page.mcp_error().is_some());
}

#[test]
fn mcp_reload_clears_pending_privacy_confirmation() {
    use quartz_types::McpPrivacy;
    for enabled in [false, true] {
        let mut page = mcp_ready_page(McpPrivacy::Aggregate);
        let SettingsEffect::LoadSettings { generation } = page.open() else {
            panic!("reopening loads fresh settings");
        };
        assert_eq!(
            page.select_mcp_privacy(McpPrivacy::Detailed),
            SettingsEffect::None
        );
        assert_eq!(page.mcp_privacy_confirm(), McpPrivacyConfirm::Pending);
        let response = wire::settings::SettingsResponse {
            mcp: wire::settings::McpSettings {
                enabled,
                privacy: McpPrivacy::Aggregate,
                allow_write: false,
            },
            ..sample_response(
                wire::settings::ResidentEnabled::Enabled,
                wire::settings::PrewarmEnabled::Enabled,
                wire::settings::PrewarmOnBattery::Blocked,
            )
        };
        page.apply_loaded(generation, Ok(response));
        assert_eq!(page.mcp_privacy_confirm(), McpPrivacyConfirm::None);
        assert_eq!(page.displayed_mcp_privacy(), Some(McpPrivacy::Aggregate));
        assert_eq!(page.confirm_mcp_privacy(), SettingsEffect::None);
        assert_eq!(page.save_activity(), SaveActivity::Idle);
        assert_eq!(page.values().expect("fresh settings").mcp.enabled, enabled);
    }
}

#[test]
fn mcp_privacy_confirmation_after_save_disables_mcp_clears_pending() {
    use quartz_types::McpPrivacy;
    let mut page = mcp_ready_page(McpPrivacy::Aggregate);
    assert_eq!(
        page.select_mcp_privacy(McpPrivacy::Detailed),
        SettingsEffect::None
    );
    let SettingsEffect::SaveSettings { generation, .. } = page.change_general(
        GeneralSettingChange::Autostart(wire::settings::AutostartEnabled::Enabled),
    ) else {
        panic!("general setting saves while confirmation is pending");
    };
    page.apply_saved(
        generation,
        Ok(sample_response(
            wire::settings::ResidentEnabled::Enabled,
            wire::settings::PrewarmEnabled::Enabled,
            wire::settings::PrewarmOnBattery::Blocked,
        )),
    );
    assert_eq!(page.mcp_privacy_confirm(), McpPrivacyConfirm::Pending);
    assert!(!page.values().expect("committed settings").mcp.enabled);
    assert_eq!(page.confirm_mcp_privacy(), SettingsEffect::None);
    assert_eq!(page.mcp_privacy_confirm(), McpPrivacyConfirm::None);
    assert_eq!(page.displayed_mcp_privacy(), Some(McpPrivacy::Aggregate));
    assert_eq!(page.save_activity(), SaveActivity::Idle);
}

#[test]
fn mcp_privacy_downgrade_saves_directly_and_accepts_committed_values() {
    use quartz_types::McpPrivacy;
    let mut page = mcp_ready_page(McpPrivacy::Detailed);
    let SettingsEffect::SaveSettings {
        request,
        generation,
    } = page.select_mcp_privacy(McpPrivacy::Aggregate)
    else {
        panic!("downgrade saves directly");
    };
    assert_eq!(
        request,
        wire::settings::SettingsSetRequest {
            mcp: Some(wire::settings::McpUpdate {
                enabled: None,
                privacy: Some(McpPrivacy::Aggregate),
                allow_write: None,
            }),
            ..Default::default()
        }
    );
    assert_eq!(page.mcp_privacy_confirm(), McpPrivacyConfirm::None);
    assert_eq!(page.displayed_mcp_privacy(), Some(McpPrivacy::Aggregate));
    let mut response = sample_response(
        wire::settings::ResidentEnabled::Enabled,
        wire::settings::PrewarmEnabled::Enabled,
        wire::settings::PrewarmOnBattery::Blocked,
    );
    response.mcp.enabled = true;
    page.apply_saved(generation, Ok(response));
    assert_eq!(page.save_activity(), SaveActivity::Idle);
    assert!(page.mcp_error().is_none());
    assert_eq!(page.displayed_mcp_privacy(), Some(McpPrivacy::Aggregate));
    assert_eq!(
        page.select_mcp_privacy(McpPrivacy::Aggregate),
        SettingsEffect::None
    );
}

#[test]
fn mcp_general_and_recording_share_the_settings_save_lock() {
    use quartz_types::McpPrivacy;
    for recording in [false, true] {
        let mut page = mcp_ready_page(McpPrivacy::Aggregate);
        let effect = if recording {
            let _ = page.select_title_retention(wire::settings::TitleRetention::Days30);
            page.confirm_title_retention()
        } else {
            page.change_general(GeneralSettingChange::Autostart(
                wire::settings::AutostartEnabled::Enabled,
            ))
        };
        let SettingsEffect::SaveSettings { generation, .. } = effect else {
            panic!("other group starts saving");
        };
        assert_eq!(page.change_mcp_enabled(false), SettingsEffect::None);
        assert_eq!(
            page.select_mcp_privacy(McpPrivacy::Detailed),
            SettingsEffect::None
        );
        assert_eq!(page.mcp_privacy_confirm(), McpPrivacyConfirm::None);
        assert!(page.values().expect("MCP unchanged").mcp.enabled);
        page.apply_saved(
            generation,
            Err(LoadDataError::from(RequestCoreError::Disconnected)),
        );
        assert_eq!(
            page.values().expect("snapshot restored").autostart,
            wire::settings::AutostartEnabled::Disabled
        );
        assert_eq!(
            page.values().expect("snapshot restored").title_retention,
            wire::settings::TitleRetention::Forever
        );
        assert!(page.values().expect("snapshot restored").mcp.enabled);
    }
    let mut page = mcp_ready_page(McpPrivacy::Aggregate);
    let SettingsEffect::SaveSettings { .. } = page.change_mcp_enabled(false) else {
        panic!("MCP starts saving");
    };
    assert_eq!(
        page.change_general(GeneralSettingChange::Autostart(
            wire::settings::AutostartEnabled::Enabled
        )),
        SettingsEffect::None
    );
    assert_eq!(
        page.select_title_retention(wire::settings::TitleRetention::Days30),
        SettingsEffect::None
    );
    assert_eq!(page.change_mcp_enabled(true), SettingsEffect::None);
}

#[test]
fn mcp_config_json_preserves_windows_paths_and_escapes_user_text() {
    for path in [
        r"C:\Program Files\Quartz\quartz-mcp.exe",
        "C:\\用户\\\"Quartz\"\\quartz-mcp.exe\n",
    ] {
        let json = build_claude_desktop_config_json(path);
        let parsed: serde_json::Value = serde_json::from_str(&json).expect("valid config JSON");
        assert_eq!(
            parsed,
            serde_json::json!({ "mcpServers": { "quartz": { "command": path } } })
        );
    }
    let status = McpBinaryStatus::Available("private-user-path".into());
    assert!(!format!("{status:?}").contains("private-user-path"));
}

#[test]
fn mcp_retry_ignores_the_previous_save_reply() {
    let mut page = ready_page();
    let SettingsEffect::SaveSettings {
        generation: previous,
        ..
    } = page.change_mcp_enabled(true)
    else {
        panic!("first enable saves settings");
    };
    page.apply_saved(
        previous,
        Err(LoadDataError::from(RequestCoreError::Disconnected)),
    );
    let SettingsEffect::SaveSettings {
        generation: active, ..
    } = page.change_mcp_enabled(true)
    else {
        panic!("retry saves settings");
    };
    assert!(page.mcp_error().is_none());
    let mut committed = sample_response(
        wire::settings::ResidentEnabled::Enabled,
        wire::settings::PrewarmEnabled::Enabled,
        wire::settings::PrewarmOnBattery::Blocked,
    );
    page.apply_saved(previous, Ok(committed.clone()));
    assert!(page.saving_mcp());
    assert!(
        page.values()
            .expect("optimistic value retained")
            .mcp
            .enabled
    );
    committed.mcp.enabled = true;
    page.apply_saved(active, Ok(committed));
    assert_eq!(page.save_activity(), SaveActivity::Idle);
    assert!(page.values().expect("committed value").mcp.enabled);
    assert!(page.mcp_error().is_none());
}

#[test]
fn mcp_write_enable_requires_confirmation_and_disable_saves_directly() {
    let mut page = mcp_ready_page(quartz_types::McpPrivacy::Aggregate);
    assert_eq!(page.change_mcp_write(true), SettingsEffect::None);
    assert_eq!(page.mcp_write_confirm(), McpWriteConfirm::Pending);
    assert!(!page.values().expect("saved").mcp.allow_write);

    page.cancel_mcp_write();
    assert_eq!(page.mcp_write_confirm(), McpWriteConfirm::None);
    assert_eq!(page.confirm_mcp_write(), SettingsEffect::None);

    assert_eq!(page.change_mcp_write(true), SettingsEffect::None);
    let SettingsEffect::SaveSettings {
        request,
        generation,
    } = page.confirm_mcp_write()
    else {
        panic!("confirmation saves allow_write");
    };
    assert_eq!(
        request,
        wire::settings::SettingsSetRequest {
            mcp: Some(wire::settings::McpUpdate {
                enabled: None,
                privacy: None,
                allow_write: Some(true),
            }),
            ..Default::default()
        }
    );
    assert!(page.saving_mcp_write());
    assert!(page.values().expect("optimistic").mcp.allow_write);

    let mut committed = sample_response(
        wire::settings::ResidentEnabled::Enabled,
        wire::settings::PrewarmEnabled::Enabled,
        wire::settings::PrewarmOnBattery::Blocked,
    );
    committed.mcp = wire::settings::McpSettings {
        enabled: true,
        privacy: quartz_types::McpPrivacy::Aggregate,
        allow_write: true,
    };
    page.apply_saved(generation, Ok(committed));
    assert!(!page.saving_mcp_write());

    let SettingsEffect::SaveSettings { request, .. } = page.change_mcp_write(false) else {
        panic!("disabling write saves directly");
    };
    assert_eq!(
        request,
        wire::settings::SettingsSetRequest {
            mcp: Some(wire::settings::McpUpdate {
                enabled: None,
                privacy: None,
                allow_write: Some(false),
            }),
            ..Default::default()
        }
    );
}
