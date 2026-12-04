use super::*;

pub(in crate::app::shell) fn parse_uuid(text: &str) -> wire::Uuid {
    text.parse().expect("preview fixture UUID is valid")
}

pub(in crate::app::shell) fn sample_day_date() -> wire::topic::LocalDate {
    jiff::civil::date(2026, 11, 16)
}

pub(in crate::app::shell) fn sample_day_start_utc_ms() -> i64 {
    sample_day_date()
        .at(0, 0, 0, 0)
        .to_zoned_datetime(jiff::tz::TimeZone::UTC)
        .expect("sample date at UTC midnight")
        .timestamp()
        .as_millisecond()
}

pub(in crate::app::shell) fn fixture_settings_load_failed() -> crate::model::SettingsPage {
    let mut page = crate::model::SettingsPage::new();
    if let crate::model::SettingsEffect::LoadSettings { generation } = page.open() {
        page.apply_loaded(generation, Err(LoadDataError::InvalidData));
    }
    page
}

pub(in crate::app::shell) fn fixture_selfreg_settings(
    formatter: Formatter,
) -> Option<crate::model::selfreg::settings::SelfregSettingsCard> {
    let mut card = crate::model::selfreg::settings::SelfregSettingsCard::default();
    let chain = "00000000-0000-4000-8000-000000000001"
        .parse::<wire::selfreg::ProtocolObjectId>()
        .ok()?;
    let run = "00000000-0000-4000-8000-000000000002"
        .parse::<wire::selfreg::ProtocolObjectId>()
        .ok()?;
    card.apply_settings(wire::settings::SelfregSettings {
        enabled: wire::settings::SelfregEnabled::Enabled,
        hotkey_chain: Some(chain.clone()),
        hotkeys: wire::settings::HotkeyBindings {
            reserve: Some(wire::settings::HotkeyBinding {
                modifiers: 7,
                key: b'R',
            }),
            start: Some(wire::settings::HotkeyBinding {
                modifiers: 7,
                key: b'S',
            }),
            immediate: Some(wire::settings::HotkeyBinding {
                modifiers: 7,
                key: b'I',
            }),
            report: Some(wire::settings::HotkeyBinding {
                modifiers: 7,
                key: b'P',
            }),
        },
        ..Default::default()
    });
    card.chains = vec![
        (chain.clone(), formatter.text(Msg::SampleFocusDeepWork)),
        (
            run.clone(),
            formatter.text(crate::format::preview::Msg::SampleFocusRunning.into()),
        ),
    ];
    card.objects = card.chains.clone();
    let source = serde_json::from_value(serde_json::json!({
            "id": "00000000-0000-4000-8000-000000000003", "name": formatter.text(crate::format::preview::Msg::SampleFocusPhoneSource.into()),
            "scopes": { "kinds": ["start", "reserve", "report"], "objects": [run] },
            "rate": { "max_requests": 6, "window_seconds": 60 }, "enabled": true, "generation": 2, "created_at": 0, "rotated_at": null, "last_seen": 1796026320000i64
        })).ok()?;
    card.sources = vec![source];
    Some(card)
}

pub(in crate::app::shell) fn fixture_selfreg_snapshot()
-> Result<wire::selfreg::SelfregSnapshot, serde_json::Error> {
    serde_json::from_value(
        serde_json::json!({ "instance_id": "preview", "version": 1, "enabled": true, "focus": [], "policies": [], "pending_count": 2, "logical_day": { "date": "2026-11-30", "start_utc_ms": 0, "end_utc_ms": 86400000 } }),
    )
}

pub(in crate::app::shell) fn fixture_data_info_response() -> wire::data::DataInfoResponse {
    wire::data::DataInfoResponse {
        database_path: r"%LOCALAPPDATA%\Quartz\quartz.db".to_owned(),
        database_bytes: 184 * 1024 * 1024,
        logs_path: r"%LOCALAPPDATA%\Quartz\logs".to_owned(),
        backups_path: r"%LOCALAPPDATA%\Quartz\backups".to_owned(),
        backups: vec![
            wire::data::BackupEntry {
                file_name: "quartz-2026-11-29.db".to_owned(),
                bytes: 182 * 1024 * 1024,
                created_utc_ms: 1795942800000,
                kind: wire::data::BackupKind::Manual,
            },
            wire::data::BackupEntry {
                file_name: "quartz-2026-11-02-pre-v14.db".to_owned(),
                bytes: 160 * 1024 * 1024,
                created_utc_ms: 1793654040000,
                kind: wire::data::BackupKind::Migration,
            },
            wire::data::BackupEntry {
                file_name: "quartz-2026-10-25.db".to_owned(),
                bytes: 118_400_000,
                created_utc_ms: 1792918800000,
                kind: wire::data::BackupKind::Manual,
            },
        ],
    }
}

pub(in crate::app::shell) fn fixture_core_status_response() -> wire::status::CoreStatusResponse {
    wire::status::CoreStatusResponse {
        recording: true,
        stop_reason: None,
        database: wire::status::DatabaseState::Ok,
        browser_streams: Vec::new(),
        instance_id: wire::InstanceId("preview-core-instance".to_owned()),
        core_version: wire::CoreVersion(env!("CARGO_PKG_VERSION").to_owned()),
    }
}

pub(in crate::app::shell) fn fixture_browser_hosts_response()
-> wire::browser_hosts::BrowserHostsStatusResponse {
    wire::browser_hosts::BrowserHostsStatusResponse {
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
    }
}

pub(in crate::app::shell) fn category_ref_dev() -> wire::query::CategoryRef {
    wire::query::CategoryRef::Classified {
        category: wire::query::Category {
            id: wire::query::CategoryId(1),
            uuid: wire::query::CategoryUuid(CAT_DEV_UUID.to_owned()),
            builtin_key: Some(wire::BuiltinCategory::Development),
            name: None,
            color: "cat.8".parse().expect("valid category color"),
            tendency: wire::CategoryTendency::Focus,
        }
        .into(),
    }
}

pub(in crate::app::shell) fn category_ref_learning() -> wire::query::CategoryRef {
    wire::query::CategoryRef::Classified {
        category: wire::query::Category {
            id: wire::query::CategoryId(2),
            uuid: wire::query::CategoryUuid(CAT_LEARN_UUID.to_owned()),
            builtin_key: Some(wire::BuiltinCategory::Learning),
            name: None,
            color: "cat.1".parse().expect("valid category color"),
            tendency: wire::CategoryTendency::Focus,
        }
        .into(),
    }
}

pub(in crate::app::shell) fn category_ref_entertainment() -> wire::query::CategoryRef {
    wire::query::CategoryRef::Classified {
        category: wire::query::Category {
            id: wire::query::CategoryId(4),
            uuid: wire::query::CategoryUuid(CAT_ENTERTAIN_UUID.into()),
            builtin_key: Some(wire::BuiltinCategory::Entertainment),
            name: None,
            color: "cat.13".parse().expect("valid category color"),
            tendency: wire::CategoryTendency::Distraction,
        }
        .into(),
    }
}

pub(in crate::app::shell) fn fixture_categories_response()
-> wire::categories::CategoriesListResponse {
    wire::categories::CategoriesListResponse {
        entities: vec![
            wire::categories::EditableCategory {
                uuid: parse_uuid(CAT_DEV_UUID),
                builtin_key: Some(wire::BuiltinCategory::Development),
                parent_uuid: None,
                name: None,
                color: "cat.8".parse().expect("valid category color"),
                tendency: wire::CategoryTendency::Focus,
                sort_order: 0,
                archived: false,
            },
            wire::categories::EditableCategory {
                uuid: parse_uuid(CAT_LEARN_UUID),
                builtin_key: Some(wire::BuiltinCategory::Learning),
                parent_uuid: None,
                name: None,
                color: "cat.1".parse().expect("valid category color"),
                tendency: wire::CategoryTendency::Focus,
                sort_order: 1,
                archived: false,
            },
            wire::categories::EditableCategory {
                uuid: parse_uuid(CAT_COMM_UUID),
                builtin_key: Some(wire::BuiltinCategory::Communication),
                parent_uuid: None,
                name: None,
                color: "cat.3".parse().expect("valid category color"),
                tendency: wire::CategoryTendency::Neutral,
                sort_order: 2,
                archived: false,
            },
            wire::categories::EditableCategory {
                uuid: parse_uuid(CAT_ENTERTAIN_UUID),
                builtin_key: Some(wire::BuiltinCategory::Entertainment),
                parent_uuid: None,
                name: None,
                color: "cat.13".parse().expect("valid category color"),
                tendency: wire::CategoryTendency::Distraction,
                sort_order: 3,
                archived: false,
            },
            wire::categories::EditableCategory {
                uuid: parse_uuid(CAT_SYSTEM_UUID),
                builtin_key: Some(wire::BuiltinCategory::System),
                parent_uuid: None,
                name: None,
                color: "cat.10".parse().expect("valid category color"),
                tendency: wire::CategoryTendency::Neutral,
                sort_order: 4,
                archived: false,
            },
            wire::categories::EditableCategory {
                uuid: parse_uuid(CAT_BROWSE_UUID),
                builtin_key: None,
                parent_uuid: None,
                name: Some("浏览".into()),
                color: "cat.2".parse().expect("valid category color"),
                tendency: wire::CategoryTendency::Neutral,
                sort_order: 5,
                archived: false,
            },
            wire::categories::EditableCategory {
                uuid: parse_uuid(CAT_RESEARCH_UUID),
                builtin_key: None,
                parent_uuid: None,
                name: Some("Research".to_owned()),
                color: "cat.14".parse().expect("valid category color"),
                tendency: wire::CategoryTendency::Focus,
                sort_order: 6,
                archived: false,
            },
            wire::categories::EditableCategory {
                uuid: parse_uuid(CAT_ARCHIVED_UUID),
                builtin_key: None,
                parent_uuid: None,
                name: Some("Legacy Archive".to_owned()),
                color: "cat.9".parse().expect("valid category color"),
                tendency: wire::CategoryTendency::Neutral,
                sort_order: 7,
                archived: true,
            },
        ],
        versions: wire::query::QueryVersions(PREVIEW_RULES_VERSION.to_owned()),
        truncated: false,
    }
}

pub(in crate::app::shell) fn fixture_rule_tree_responses() -> Vec<wire::rules::RuleSetsTreeResponse>
{
    let versions = wire::query::QueryVersions(PREVIEW_RULES_VERSION.to_owned());
    vec![
        wire::rules::RuleSetsTreeResponse {
            kind: wire::rules::AuthoredRuleKind::Classification,
            effective_version: "cls-eff-1".to_owned(),
            nodes: vec![
                wire::rules::RuleSetNode {
                    key: "builtin.classification".to_owned(),
                    name: "Built-in classification".to_owned(),
                    parent: None,
                    version: 1,
                    enabled: true,
                    sibling_order: 0,
                    source: wire::rules::RuleSetSource::Builtin,
                    counts: wire::rules::RuleSetCounts {
                        added: 12,
                        overridden: 0,
                        disabled: 0,
                    },
                    warnings: Vec::new(),
                },
                wire::rules::RuleSetNode {
                    key: PREVIEW_USER_SET_KEY.to_owned(),
                    name: "Study sites".to_owned(),
                    parent: Some("builtin.classification".to_owned()),
                    version: PREVIEW_USER_SET_VERSION,
                    enabled: true,
                    sibling_order: 0,
                    source: wire::rules::RuleSetSource::User,
                    counts: wire::rules::RuleSetCounts {
                        added: 2,
                        overridden: 1,
                        disabled: 1,
                    },
                    warnings: Vec::new(),
                },
                wire::rules::RuleSetNode {
                    key: "user.weekend-mode".to_owned(),
                    name: "Weekend mode".to_owned(),
                    parent: Some("builtin.classification".to_owned()),
                    version: 1,
                    enabled: false,
                    sibling_order: 1,
                    source: wire::rules::RuleSetSource::User,
                    counts: wire::rules::RuleSetCounts {
                        added: 1,
                        overridden: 0,
                        disabled: 1,
                    },
                    warnings: Vec::new(),
                },
            ],
            versions: versions.clone(),
            truncated: false,
        },
        wire::rules::RuleSetsTreeResponse {
            kind: wire::rules::AuthoredRuleKind::Extraction,
            effective_version: "ext-eff-1".to_owned(),
            nodes: vec![wire::rules::RuleSetNode {
                key: "builtin.extraction".to_owned(),
                name: "Built-in extraction".to_owned(),
                parent: None,
                version: 1,
                enabled: true,
                sibling_order: 0,
                source: wire::rules::RuleSetSource::Builtin,
                counts: wire::rules::RuleSetCounts {
                    added: 6,
                    overridden: 0,
                    disabled: 0,
                },
                warnings: Vec::new(),
            }],
            versions: versions.clone(),
            truncated: false,
        },
        wire::rules::RuleSetsTreeResponse {
            kind: wire::rules::AuthoredRuleKind::Privacy,
            effective_version: "prv-eff-1".to_owned(),
            nodes: vec![wire::rules::RuleSetNode {
                key: "builtin.privacy".to_owned(),
                name: "Built-in privacy".to_owned(),
                parent: None,
                version: 1,
                enabled: true,
                sibling_order: 0,
                source: wire::rules::RuleSetSource::Builtin,
                counts: wire::rules::RuleSetCounts {
                    added: 4,
                    overridden: 0,
                    disabled: 0,
                },
                warnings: Vec::new(),
            }],
            versions,
            truncated: false,
        },
    ]
}

pub(in crate::app::shell) fn fixture_user_set_detail_response() -> wire::rules::RuleSetsGetResponse
{
    let mut response = wire::rules::RuleSetsGetResponse {
        key: PREVIEW_USER_SET_KEY.to_owned(),
        name: "Study sites".to_owned(),
        version: PREVIEW_USER_SET_VERSION,
        parent_version: Some(1),
        entries: vec![
            wire::rules::RuleSetEntry {
                entry_kind: wire::rules::RuleEntryKind::Rule,
                content: wire::rules::RuleEntryContent {
                    id: Some("docs-site".to_owned()),
                    target: None,
                    reason: None,
                    label: Some("Reference docs".to_owned()),
                    priority: Some(60),
                    detector: None,
                    languages: None,
                    verified: None,
                    label_key: None,
                    category: Some(parse_uuid(CAT_LEARN_UUID)),
                    r#match: Some(wire::rules::RuleMatch::All),
                    when: Some(vec![wire::rules::RuleCondition {
                        field: wire::RuleField::Domain,
                        op: wire::RuleOperator::DomainSuffix,
                        value: "docs.example".to_owned(),
                        case_sensitive: false,
                        negate: false,
                    }]),
                    app: None,
                    pattern: None,
                    window_title: None,
                    web: None,
                    predicate: None,
                    caps: None,
                },
                provenance: vec![wire::rules::RuleProvenance {
                    key: PREVIEW_USER_SET_KEY.to_owned(),
                    version: PREVIEW_USER_SET_VERSION,
                    id: "docs-site".to_owned(),
                }],
                state: wire::rules::RuleEntryState::Effective,
            },
            wire::rules::RuleSetEntry {
                entry_kind: wire::rules::RuleEntryKind::Override,
                content: wire::rules::RuleEntryContent {
                    id: Some("notes-app".to_owned()),
                    target: Some("builtin.classification/notes-app".into()),
                    reason: None,
                    label: Some("Notes workspace".to_owned()),
                    priority: Some(55),
                    detector: None,
                    languages: None,
                    verified: None,
                    label_key: None,
                    category: Some(parse_uuid(CAT_LEARN_UUID)),
                    r#match: Some(wire::rules::RuleMatch::All),
                    when: Some(vec![wire::rules::RuleCondition {
                        field: wire::RuleField::ExeName,
                        op: wire::RuleOperator::Equals,
                        value: "obsidian.exe".to_owned(),
                        case_sensitive: false,
                        negate: false,
                    }]),
                    app: None,
                    pattern: None,
                    window_title: None,
                    web: None,
                    predicate: None,
                    caps: None,
                },
                provenance: vec![wire::rules::RuleProvenance {
                    key: PREVIEW_USER_SET_KEY.to_owned(),
                    version: PREVIEW_USER_SET_VERSION,
                    id: "notes-app".to_owned(),
                }],
                state: wire::rules::RuleEntryState::Effective,
            },
            wire::rules::RuleSetEntry {
                entry_kind: wire::rules::RuleEntryKind::Rule,
                content: wire::rules::RuleEntryContent {
                    id: Some("study-video".into()),
                    target: None,
                    reason: None,
                    label: Some("Study video portals".to_owned()),
                    priority: Some(50),
                    detector: None,
                    languages: None,
                    verified: None,
                    label_key: None,
                    category: Some(parse_uuid(CAT_LEARN_UUID)),
                    r#match: Some(wire::rules::RuleMatch::Any),
                    when: Some(vec![
                        wire::rules::RuleCondition {
                            field: wire::RuleField::Domain,
                            op: wire::RuleOperator::DomainSuffix,
                            value: "coursera.org".to_owned(),
                            case_sensitive: false,
                            negate: false,
                        },
                        wire::rules::RuleCondition {
                            field: wire::RuleField::Domain,
                            op: wire::RuleOperator::DomainSuffix,
                            value: "edx.org".into(),
                            case_sensitive: false,
                            negate: false,
                        },
                    ]),
                    app: None,
                    pattern: None,
                    window_title: None,
                    web: None,
                    predicate: None,
                    caps: None,
                },
                provenance: vec![wire::rules::RuleProvenance {
                    key: PREVIEW_USER_SET_KEY.into(),
                    version: PREVIEW_USER_SET_VERSION,
                    id: "study-video".into(),
                }],
                state: wire::rules::RuleEntryState::Effective,
            },
        ],
        versions: wire::query::QueryVersions(PREVIEW_RULES_VERSION.to_owned()),
        truncated: false,
    };
    if let Some(mut disabled) = response.entries.first().cloned() {
        disabled.entry_kind = wire::rules::RuleEntryKind::Disable;
        disabled.state = wire::rules::RuleEntryState::Disabled;
        disabled.content.id = None;
        disabled.content.target = Some("builtin.classification/browser-video".into());
        disabled.content.label = Some("Video sites".into());
        disabled.content.priority = Some(40);
        disabled.content.when = Some(vec![
            wire::rules::RuleCondition {
                field: wire::RuleField::Domain,
                op: wire::RuleOperator::Equals,
                value: "bilibili.com".into(),
                case_sensitive: false,
                negate: false,
            },
            wire::rules::RuleCondition {
                field: wire::RuleField::Domain,
                op: wire::RuleOperator::Equals,
                value: "youtube.com".into(),
                case_sensitive: false,
                negate: false,
            },
        ]);
        disabled.content.r#match = Some(wire::rules::RuleMatch::Any);
        disabled.content.category = Some(parse_uuid(CAT_ENTERTAIN_UUID));
        disabled.provenance = vec![wire::rules::RuleProvenance {
            key: "builtin.classification".into(),
            version: 1,
            id: "browser-video".into(),
        }];
        response.entries.push(disabled);
    }
    response
}

pub(in crate::app::shell) fn fixture_rule_editor_invalid_text() -> String {
    r#"format = "quartz-rules/1"

[set]
key = "user.study-sites"
kind = "classification"
name = "Study sites"
parent = "builtin.classification"

[[rule]]
id = "docs-site"
label = "Reference docs"
category = "builtin:learning"
priority = 60
match = "all"
when = [
  { field = "web.domian", op = "equals", value = "docs.example" },
]
"#
    .to_owned()
}

pub(in crate::app::shell) fn fixture_rule_editor_valid_text() -> String {
    r#"format = "quartz-rules/1"

[set]
key = "user.study-sites"
kind = "classification"
name = "Study sites"
parent = "builtin.classification"

[[rule]]
id = "docs-site"
label = "Reference docs"
category = "builtin:learning"
priority = 60
match = "all"
when = [
  { field = "web.domain", op = "domain_suffix", value = "docs.example" },
]

[[rule]]
id = "notes-app"
label = "Notes workspace"
category = "builtin:development"
priority = 55
match = "all"
when = [
  { field = "app.exe_name", op = "equals", value = "obsidian.exe" },
]
"#
    .to_owned()
}

pub(in crate::app::shell) fn fixture_rule_preview_response(
    day_start: i64,
) -> wire::rules::RulesPreviewResponse {
    wire::rules::RulesPreviewResponse {
        rules: vec![
            wire::rules::RulePreviewStatistics {
                rule: "user.study-sites/docs-site".to_owned(),
                matched_count: 41,
                matched_ms: 30 * MINUTE_MS,
                effective_ms: 30 * MINUTE_MS,
            },
            wire::rules::RulePreviewStatistics {
                rule: "user.study-sites/notes-app".to_owned(),
                matched_count: 12,
                matched_ms: 20 * MINUTE_MS,
                effective_ms: 20 * MINUTE_MS,
            },
            wire::rules::RulePreviewStatistics {
                rule: "user.study-sites/study-video".into(),
                matched_count: 3,
                matched_ms: 5 * MINUTE_MS,
                effective_ms: 5 * MINUTE_MS,
            },
        ],
        totals: wire::rules::RulePreviewTotals {
            before: wire::rules::RulePreviewSideTotals {
                active_ms: 41 * HOUR_MS + 12 * MINUTE_MS,
                categories: vec![
                    wire::rules::PreviewCategoryRank {
                        category: category_ref_learning(),
                        active_ms: HOUR_MS,
                    },
                    wire::rules::PreviewCategoryRank {
                        category: category_ref_entertainment(),
                        active_ms: 3 * HOUR_MS + 10 * MINUTE_MS,
                    },
                ],
            },
            after: wire::rules::RulePreviewSideTotals {
                active_ms: 41 * HOUR_MS + 12 * MINUTE_MS,
                categories: vec![
                    wire::rules::PreviewCategoryRank {
                        category: category_ref_learning(),
                        active_ms: HOUR_MS + 30 * MINUTE_MS,
                    },
                    wire::rules::PreviewCategoryRank {
                        category: category_ref_entertainment(),
                        active_ms: 2 * HOUR_MS + 40 * MINUTE_MS,
                    },
                ],
            },
        },
        document_change_count: 23,
        further_hidden_count: 0,
        samples: vec![
            wire::rules::RulePreviewSample {
                start_utc_ms: day_start + 9 * HOUR_MS + 15 * MINUTE_MS,
                end_utc_ms: day_start + 9 * HOUR_MS + 45 * MINUTE_MS,
                clock_segment_id: wire::query::ClockSegmentId(101),
                rule: "user.study-sites/docs-site".to_owned(),
                before: wire::rules::RulePreviewOutput::Classification {
                    category: wire::query::CategoryRef::Unclassified,
                },
                after: wire::rules::RulePreviewOutput::Classification {
                    category: category_ref_learning(),
                },
            },
            wire::rules::RulePreviewSample {
                start_utc_ms: day_start + 10 * HOUR_MS + 30 * MINUTE_MS,
                end_utc_ms: day_start + 10 * HOUR_MS + 50 * MINUTE_MS,
                clock_segment_id: wire::query::ClockSegmentId(102),
                rule: "user.study-sites/notes-app".to_owned(),
                before: wire::rules::RulePreviewOutput::Classification {
                    category: wire::query::CategoryRef::Unclassified,
                },
                after: wire::rules::RulePreviewOutput::Classification {
                    category: category_ref_dev(),
                },
            },
            wire::rules::RulePreviewSample {
                start_utc_ms: day_start + 14 * HOUR_MS,
                end_utc_ms: day_start + 14 * HOUR_MS + 15 * MINUTE_MS,
                clock_segment_id: wire::query::ClockSegmentId(103),
                rule: "user.study-sites/private-docs".to_owned(),
                before: wire::rules::RulePreviewOutput::Extraction {
                    extraction: wire::query::TitleExtraction::default(),
                },
                after: wire::rules::RulePreviewOutput::Extraction {
                    extraction: wire::query::TitleExtraction::default(),
                },
            },
        ],
        samples_truncated: false,
    }
}

pub(in crate::app::shell) fn fixture_unclassified_website_response()
-> wire::query::QueryUnclassifiedResponse {
    wire::query::QueryUnclassifiedResponse {
        time_zone: "UTC".to_owned(),
        day_start_offset_min: 0,
        reference_range: None,
        items: [
            ("github.com", 32),
            ("developer.mozilla.org", 18),
            ("xn--mnchen-3ya.de", 5),
        ]
        .into_iter()
        .map(|(domain, minutes)| wire::query::UnclassifiedItem {
            entity: wire::query::WorkEntity::Website {
                domain: domain.to_owned(),
            },
            active_ms: minutes * MINUTE_MS,
            sample_ranges: Vec::new(),
        })
        .collect(),
        versions: wire::query::QueryVersions(PREVIEW_RULES_VERSION.to_owned()),
        truncated: false,
    }
}

pub(in crate::app::shell) fn fixture_unclassified_response()
-> wire::query::QueryUnclassifiedResponse {
    wire::query::QueryUnclassifiedResponse {
        time_zone: "UTC".to_owned(),
        day_start_offset_min: 0,
        reference_range: None,
        items: vec![
            wire::query::UnclassifiedItem {
                entity: wire::query::WorkEntity::App {
                    id: wire::query::ApplicationId(21),
                    exe_name: Some("notion.exe".to_owned()),
                    display_name: "Notion".to_owned(),
                },
                active_ms: 80 * MINUTE_MS,
                sample_ranges: Vec::new(),
            },
            wire::query::UnclassifiedItem {
                entity: wire::query::WorkEntity::App {
                    id: wire::query::ApplicationId(22),
                    exe_name: Some("figma.exe".to_owned()),
                    display_name: "Figma".to_owned(),
                },
                active_ms: 55 * MINUTE_MS,
                sample_ranges: Vec::new(),
            },
            wire::query::UnclassifiedItem {
                entity: wire::query::WorkEntity::App {
                    id: wire::query::ApplicationId(23),
                    exe_name: Some("PotPlayerMini64.exe".to_owned()),
                    display_name: "PotPlayer".to_owned(),
                },
                active_ms: 40 * MINUTE_MS,
                sample_ranges: Vec::new(),
            },
            wire::query::UnclassifiedItem {
                entity: wire::query::WorkEntity::App {
                    id: wire::query::ApplicationId(24),
                    exe_name: None,
                    display_name: String::new(),
                },
                active_ms: 5 * MINUTE_MS,
                sample_ranges: Vec::new(),
            },
            wire::query::UnclassifiedItem {
                entity: wire::query::WorkEntity::App {
                    id: wire::query::ApplicationId(25),
                    exe_name: Some("7zFM.exe".to_owned()),
                    display_name: "7-Zip".to_owned(),
                },
                active_ms: 6 * MINUTE_MS,
                sample_ranges: Vec::new(),
            },
            wire::query::UnclassifiedItem {
                entity: wire::query::WorkEntity::App {
                    id: wire::query::ApplicationId(26),
                    exe_name: None,
                    display_name: String::new(),
                },
                active_ms: 4 * MINUTE_MS,
                sample_ranges: Vec::new(),
            },
            wire::query::UnclassifiedItem {
                entity: wire::query::WorkEntity::App {
                    id: wire::query::ApplicationId(27),
                    exe_name: None,
                    display_name: String::new(),
                },
                active_ms: 3 * MINUTE_MS,
                sample_ranges: Vec::new(),
            },
        ],
        versions: wire::query::QueryVersions(PREVIEW_RULES_VERSION.to_owned()),
        truncated: false,
    }
}

pub(in crate::app::shell) fn fixture_annotations_response(
    day_start: i64,
) -> wire::annotations::QueryAnnotationsResponse {
    let items = [
        (
            ANNO_1_UUID,
            wire::annotations::AnnotationKind::OfflineActivity,
            12 * 60 + 8,
            12 * 60 + 52,
            Some(CAT_COMM_UUID),
            "Lunch & product chat",
            Some("Discussed timeline zoom"),
        ),
        (
            ANNO_2_UUID,
            wire::annotations::AnnotationKind::CategoryOverride,
            12 * 60 + 52,
            13 * 60 + 20,
            Some(CAT_LEARN_UUID),
            "Rust talk on Bilibili",
            None,
        ),
        (
            ANNO_3_UUID,
            wire::annotations::AnnotationKind::Note,
            16 * 60 + 27,
            16 * 60 + 37,
            None,
            "Rebooted laptop",
            None,
        ),
    ];
    wire::annotations::QueryAnnotationsResponse {
        entities: items
            .into_iter()
            .map(|(uuid, kind, start, end, category, label, note)| {
                wire::annotations::SavedAnnotation {
                    uuid: wire::annotations::AnnotationId(parse_uuid(uuid)),
                    kind,
                    start_utc_ms: day_start + start * MINUTE_MS,
                    end_utc_ms: day_start + end * MINUTE_MS,
                    category: category.map(|uuid| wire::annotations::AnnotationCategory::Uuid {
                        uuid: parse_uuid(uuid),
                    }),
                    label_preset: None,
                    label: Some(label.into()),
                    note: note.map(str::to_owned),
                    created_utc_ms: day_start + end * MINUTE_MS,
                    updated_utc_ms: day_start + end * MINUTE_MS,
                }
            })
            .collect(),
        versions: wire::query::QueryVersions("preview-annotations-v1".into()),
        truncated: false,
    }
}

pub(in crate::app::shell) fn sample_live_apps() -> [wire::query::ApplicationRef; 4] {
    [
        wire::query::ApplicationRef {
            id: wire::query::ApplicationId(1),
            exe_name: Some("code.exe".to_owned()),
            display_name: "Visual Studio Code".to_owned(),
            aumid: None,
        },
        wire::query::ApplicationRef {
            id: wire::query::ApplicationId(2),
            exe_name: Some("msedge.exe".to_owned()),
            display_name: "Microsoft Edge".to_owned(),
            aumid: None,
        },
        wire::query::ApplicationRef {
            id: wire::query::ApplicationId(3),
            exe_name: Some("Feishu.exe".to_owned()),
            display_name: "飞书".to_owned(),
            aumid: None,
        },
        wire::query::ApplicationRef {
            id: wire::query::ApplicationId(4),
            exe_name: Some("WindowsTerminal.exe".to_owned()),
            display_name: "Windows Terminal".to_owned(),
            aumid: None,
        },
    ]
}

pub(in crate::app::shell) fn sample_live_day() -> Day {
    sample_live_day_with_websites(Vec::new())
}

pub(in crate::app::shell) fn sample_live_day_with_websites(
    websites: Vec<wire::query::WebsiteRank>,
) -> Day {
    use crate::model::RankingKind;
    let day = crate::model::preview::sample::SampleDay::new().day;
    let apps = today_rankings(&day, RankingKind::Apps).expect("Today app ranks");
    let documents = today_rankings(&day, RankingKind::Documents).expect("Today document ranks");
    let sites = if websites.is_empty() {
        today_rankings(&day, RankingKind::Domains).expect("Today site ranks")
    } else {
        websites
            .into_iter()
            .map(|site| {
                crate::model::RankRow::website(
                    site.domain,
                    std::time::Duration::from_millis(
                        u64::try_from(site.active_ms)
                            .expect("preview website duration is positive"),
                    ),
                )
            })
            .collect()
    };
    day.into_preview_live([apps, documents, sites])
}

#[cfg(test)]
pub(in crate::app::shell) fn fixture_preview_websites() -> Vec<wire::query::WebsiteRank> {
    vec![
        wire::query::WebsiteRank {
            domain: "github.com".to_owned(),
            active_ms: 48 * MINUTE_MS,
        },
        wire::query::WebsiteRank {
            domain: "docs.rs".to_owned(),
            active_ms: 32 * MINUTE_MS,
        },
        wire::query::WebsiteRank {
            domain: "developer.mozilla.org".to_owned(),
            active_ms: 18 * MINUTE_MS,
        },
        wire::query::WebsiteRank {
            domain: "xn--mnchen-3ya.de".to_owned(),
            active_ms: 11 * MINUTE_MS,
        },
        wire::query::WebsiteRank {
            domain: wire::browser::INTERNAL_BROWSER_DOMAIN.to_owned(),
            active_ms: 4 * MINUTE_MS,
        },
        wire::query::WebsiteRank {
            domain: wire::browser::LOCAL_FILE_BROWSER_DOMAIN.to_owned(),
            active_ms: 2 * MINUTE_MS,
        },
    ]
}

pub(in crate::app::shell) fn fixture_selected_segment_details(day: &Day) -> OpenDetails {
    let segment_id = crate::model::preview::sample::SampleDay::new().details_segment;
    let subject = DetailsSubject::Segment(segment_id);
    let request = day
        .detail_request(subject)
        .expect("live day builds segment detail request");
    let segment = day
        .segment(segment_id)
        .expect("browser sample segment exists");
    let range = day
        .utc_range(segment.span)
        .expect("live day converts span to UTC range");
    let [_, app, _, _] = sample_live_apps();
    let app_id = app.id;
    let date = day.date();
    let daily_minutes = [95_i64, 80, 120, 70, 40, 20, 95];
    let daily = daily_minutes
        .into_iter()
        .enumerate()
        .map(|(index, minutes)| {
            let days_ago = i64::try_from(wire::query::ENTITY_DETAIL_DAYS - 1 - index)
                .expect("entity detail day offset fits");
            wire::query::EntityDailyDuration {
                local_date: date
                    .checked_sub(jiff::Span::new().days(days_ago))
                    .expect("sample date minus days fits"),
                active_ms: minutes * MINUTE_MS,
            }
        })
        .collect();
    let detail_data = DetailData {
        request: request.clone(),
        intervals: vec![wire::query::TimelineSegment {
            domain: segment.domain.clone(),
            extraction: None,
            document_ref: None,
            start_utc_ms: range.start,
            end_utc_ms: range.end,
            duration_ms: range.end - range.start,
            clock_segment_id: Some(wire::query::ClockSegmentId(7)),
            activity: wire::query::Activity::Active,
            category: category_ref_dev(),
            category_source: wire::query::CategorySource::Rule {
                rule: "builtin.classification/github@1"
                    .parse()
                    .expect("preview rule identity"),
            },
            app: Some(app.clone()),
            window_instance: None,
            title: Some(segment.title.clone()),
        }],
        entities: vec![EntityData {
            entity: EntityKey::App(app_id),
            daily,
            titles: vec![
                wire::query::EntityTitleDuration {
                    title: segment.title.clone(),
                    duration_ms: range.end - range.start,
                },
                wire::query::EntityTitleDuration {
                    title: "docs.rs".to_owned(),
                    duration_ms: 12 * MINUTE_MS,
                },
            ],
            rules: Vec::new(),
        }],
    };
    let loaded = LiveDetails::from_protocol(detail_data).expect("preview segment details map");
    let color = Some(day.category(segment.category).color);
    OpenDetails {
        subject,
        content: PanelContent::Live(LivePanel {
            request,
            heading: PanelHeading::Text(app.display_name),
            subtitle: app.exe_name,
            color,
            phase: DetailPhase::Ready(loaded),
        }),
    }
}

pub(in crate::app::shell) fn fixture_week_range_response(
    week_start: wire::topic::LocalDate,
) -> wire::query::QueryRangeResponse {
    let cat =
        |id: i64,
         uuid: &str,
         builtin_key: Option<wire::BuiltinCategory>,
         name: Option<&str>,
         color: &str,
         tendency: wire::CategoryTendency| wire::query::CategoryRef::Classified {
            category: wire::query::Category {
                id: wire::query::CategoryId(id),
                uuid: wire::query::CategoryUuid(uuid.to_owned()),
                builtin_key,
                name: name.map(str::to_owned),
                color: color.parse().expect("valid category color"),
                tendency,
            }
            .into(),
        };
    let dev = cat(
        1,
        CAT_DEV_UUID,
        Some(wire::BuiltinCategory::Development),
        None,
        "cat.8",
        wire::CategoryTendency::Focus,
    );
    let learn = cat(
        2,
        CAT_LEARN_UUID,
        Some(wire::BuiltinCategory::Learning),
        None,
        "cat.1",
        wire::CategoryTendency::Focus,
    );
    let comm = cat(
        3,
        CAT_COMM_UUID,
        Some(wire::BuiltinCategory::Communication),
        None,
        "cat.3",
        wire::CategoryTendency::Neutral,
    );
    let entertain = cat(
        4,
        CAT_ENTERTAIN_UUID,
        Some(wire::BuiltinCategory::Entertainment),
        None,
        "cat.13",
        wire::CategoryTendency::Distraction,
    );
    let browse = cat(
        6,
        CAT_BROWSE_UUID,
        None,
        Some("浏览"),
        "cat.2",
        wire::CategoryTendency::Neutral,
    );

    let bucket = |offset_days: i64, entries: Vec<(wire::query::CategoryRef, i64)>| {
        let start_date = week_start
            .checked_add(jiff::ToSpan::days(offset_days))
            .expect("fixture week day");
        let end_date = start_date.tomorrow().expect("fixture week next day");
        let active_ms: i64 = entries.iter().map(|(_, ms)| *ms).sum();
        let groups = entries
            .into_iter()
            .map(|(category, ms)| wire::query::RangeGroup {
                dimension: wire::query::RangeDimension::Category,
                entity: wire::query::RangeEntity::Category(wire::query::CategoryEntity::Category {
                    category,
                }),
                active_ms: ms,
            })
            .collect();
        wire::query::RangeSummaryBucket {
            start_date,
            end_date,
            active_ms,
            groups,
        }
    };

    let categories = [
        dev,
        learn,
        comm,
        entertain,
        browse,
        wire::query::CategoryRef::Unclassified,
    ];
    let hours = [
        [442, 0, 162, 67, 50, 24],
        [390, 80, 150, 50, 0, 20],
        [0, 0, 0, 0, 0, 0],
        [560, 90, 110, 30, 0, 20],
        [160, 70, 160, 120, 40, 10],
        [85, 220, 40, 30, 0, 25],
    ];
    let buckets = hours
        .into_iter()
        .zip(0_i64..)
        .map(|(values, offset)| {
            bucket(
                offset,
                categories
                    .iter()
                    .cloned()
                    .zip(values)
                    .filter(|(_, value)| *value > 0)
                    .map(|(category, value)| (category, i64::from(value) * HOUR_MS / 100))
                    .collect(),
            )
        })
        .collect();

    wire::query::QueryRangeResponse {
        time_zone: "Asia/Shanghai".to_owned(),
        day_start_offset_min: 240,
        reference_range: None,
        buckets,
        versions: wire::query::QueryVersions("preview-week-v1".to_owned()),
        truncated: false,
    }
}
