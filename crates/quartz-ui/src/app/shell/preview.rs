//! Fixed presentation inputs for the preview; no pipe or background queries.

use std::collections::BTreeMap;

use gpui_kit::{Context, Window, point, px};
use quartz_protocol::{
    self as wire,
    state::{LocaleSettings, StateSnapshot},
    status::StopReason,
};

use super::{
    AppShell, OpenDetails, PanelContent, SelfRegScreen, WeekScreen,
    calendar::CalendarMonth,
    live::LoadPhase,
    live_details::{DetailPhase, LivePanel, PanelHeading},
    rules_host::RulesEvent,
    rules_screen::RulesScreen,
    timeline::{SegmentContextMenu, TimelineDragMode},
};
use crate::{
    app::preview::{PreviewState, TodayPreviewState},
    format::{Formatter, Msg},
    link::{DetailData, EntityData, EntityKey, LoadDataError, UtcRange},
    model::{
        AnnotationEditorEffect, Day, DetailsSubject, QueryProgress, RuleEditorEffect,
        RuleImportEffect, RulesEffect, RulesTab, SegmentId, TimeOfDay, TimeSpan,
        UnclassifiedEffect, WeekEffect, live_details::LiveDetails, weekday_from_protocol,
    },
    timeline_scale::RangeSelectGesture,
};

mod focus;

const MINUTE_MS: i64 = 60_000;
const HOUR_MS: i64 = 60 * MINUTE_MS;
/// Vertical offset from the top of the timeline plot to the first application swimlane.
const CLASSIFY_MENU_PLOT_OFFSET_Y: f32 = 40.;
/// Initial fallback position for the classify-as menu before plot bounds are measured.
const CLASSIFY_MENU_FALLBACK_X: f32 = 560.;
const CLASSIFY_MENU_FALLBACK_Y: f32 = 280.;

/// Unclassified VS Code interval in the shared Today fixture.
#[cfg(test)]
const CLASSIFY_SEGMENT_ID: SegmentId = SegmentId::new(16);

const PREVIEW_RULES_VERSION: &str = "preview-rules-v1";
const PREVIEW_USER_SET_KEY: &str = "user.study-sites";
const PREVIEW_USER_SET_VERSION: u32 = 3;
const PREVIEW_PROGRESS_DONE: u32 = 120;
const PREVIEW_PROGRESS_TOTAL: u32 = 365;
const PREVIEW_WEEK_PROGRESS_DONE: u32 = 4;
const PREVIEW_WEEK_PROGRESS_TOTAL: u32 = 6;
/// Offset from week start to today in the Week preview so the 7th day is one empty future day.
const PREVIEW_WEEK_TODAY_OFFSET: i64 = 5;

const CAT_DEV_UUID: &str = "11111111-1111-4111-8111-111111111111";
const CAT_LEARN_UUID: &str = "22222222-2222-4222-8222-222222222222";
const CAT_COMM_UUID: &str = "33333333-3333-4333-8333-333333333333";
const CAT_ENTERTAIN_UUID: &str = "44444444-4444-4444-8444-444444444444";
const CAT_SYSTEM_UUID: &str = "55555555-5555-4555-8555-555555555555";
const CAT_RESEARCH_UUID: &str = "66666666-6666-4666-8666-666666666666";
const CAT_ARCHIVED_UUID: &str = "77777777-7777-4777-8777-777777777777";
const CAT_BROWSE_UUID: &str = "99999999-9999-4999-8999-999999999999";
const CAT_NEW_UUID: &str = "88888888-8888-4888-8888-888888888888";

const ANNO_1_UUID: &str = "aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa";
const ANNO_2_UUID: &str = "bbbbbbbb-bbbb-4bbb-8bbb-bbbbbbbbbbbb";
const ANNO_3_UUID: &str = "cccccccc-cccc-4ccc-8ccc-cccccccccccc";

/// Plot-relative overlay that preview recomputes once GPUI lays out the timeline plot bounds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum PreviewTimelineOverlay {
    DragSelect(TimeSpan),
    ClassifyMenu {
        span: TimeSpan,
        range: UtcRange,
        segment: SegmentId,
    },
}

/// Which Settings section a preview screenshot anchors at the top of the viewport.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(super) enum SettingsPreviewSection {
    #[default]
    All,
    Recording,
    Selfreg,
    Data,
    Browser,
    About,
}

#[derive(Debug)]
pub(super) struct PreviewDay {
    pub overview: Option<PreviewOverview>,
    pub snapshot: StateSnapshot,
    pub phase: LoadPhase,
    pub failure: Option<LoadDataError>,
    pub timeline_overlay: Option<PreviewTimelineOverlay>,
}

/// The web design supplies independent overview totals and timeline intervals.
#[derive(Debug)]
pub(super) struct PreviewOverview {
    pub summary: crate::model::DaySummary,
    pub categories: Vec<crate::model::CategoryTotal>,
}

fn today_overview(day: &Day) -> Option<PreviewOverview> {
    use crate::model::{BuiltinCategory, CategoryName, CategoryTotal, DaySummary, Share};
    use std::time::Duration;
    let minutes = |value: u64| Duration::from_secs(value * 60);
    let categories = [
        (CategoryName::Builtin(BuiltinCategory::Development), 265),
        (CategoryName::Builtin(BuiltinCategory::Communication), 97),
        (CategoryName::Builtin(BuiltinCategory::Entertainment), 40),
        (CategoryName::Custom("浏览".into()), 30),
        (CategoryName::Uncategorized, 15),
    ]
    .into_iter()
    .filter_map(|(name, duration)| {
        day.category_totals()
            .iter()
            .find(|entry| day.category(entry.category).name == name)
            .map(|entry| CategoryTotal {
                category: entry.category,
                total: minutes(duration),
            })
    })
    .collect();
    Some(PreviewOverview {
        summary: DaySummary {
            active: minutes(447),
            focus: Share::of(minutes(265), minutes(447)),
            distraction: Share::of(minutes(40), minutes(447)),
            unclassified: minutes(15),
            longest_focus_streak: minutes(105),
            switches: 22,
        },
        categories,
    })
}

pub(super) fn selection_breakdown(
    span: TimeSpan,
) -> Option<Vec<(crate::model::CategoryName, std::time::Duration)>> {
    use crate::model::{BuiltinCategory, CategoryName};
    (span == TimeSpan::new(TimeOfDay::hm(10, 20), TimeOfDay::hm(11, 5))).then(|| {
        [
            (CategoryName::Builtin(BuiltinCategory::Development), 34),
            (CategoryName::Builtin(BuiltinCategory::Communication), 1),
            (CategoryName::Custom("浏览".into()), 10),
        ]
        .into_iter()
        .map(|(name, minutes)| (name, std::time::Duration::from_secs(minutes * 60)))
        .collect()
    })
}

pub(super) fn today_rankings(
    day: &Day,
    kind: crate::model::RankingKind,
) -> Option<Vec<crate::model::RankRow>> {
    use crate::model::{
        BuiltinCategory, CategoryName, CategoryTotal, RankKey, RankLabel, RankingKind,
    };
    use std::time::Duration;
    let category_id = |name: CategoryName| {
        day.category_totals()
            .iter()
            .find(|part| day.category(part.category).name == name)
            .map(|part| part.category)
    };
    let dev = category_id(CategoryName::Builtin(BuiltinCategory::Development))?;
    let comm = category_id(CategoryName::Builtin(BuiltinCategory::Communication))?;
    let ent = category_id(CategoryName::Builtin(BuiltinCategory::Entertainment))?;
    let browse = category_id(CategoryName::Custom("浏览".into()))?;
    let none = category_id(CategoryName::Uncategorized)?;
    let parts = |values: &[(crate::model::CategoryId, u64)]| {
        values
            .iter()
            .map(|(category, minutes)| CategoryTotal {
                category: *category,
                total: Duration::from_secs(minutes * 60),
            })
            .collect::<Vec<_>>()
    };
    let mut rows = if kind == RankingKind::Domains && !day.websites().is_empty() {
        day.websites().to_vec()
    } else {
        day.ranking(kind).to_vec()
    };
    match kind {
        RankingKind::Apps => {
            for row in &mut rows {
                if let RankKey::App(app) = row.key {
                    row.parts = match day.app(app).exe.as_str() {
                        "code.exe" => parts(&[(dev, 230), (none, 15)]),
                        "msedge.exe" => parts(&[(dev, 25), (browse, 30), (ent, 40)]),
                        "Feishu.exe" => parts(&[(comm, 67)]),
                        "WeChat.exe" => parts(&[(comm, 30)]),
                        _ => parts(&[(dev, 10)]),
                    };
                    row.total = row.parts.iter().map(|part| part.total).sum();
                }
            }
            rows.sort_by_key(|row| std::cmp::Reverse(row.total));
        }
        RankingKind::Domains => {
            let template = rows.first()?.clone();
            rows = [
                ("github.com", 48, dev),
                ("docs.rs", 32, dev),
                ("zhihu.com", 21, ent),
                ("bilibili.com", 15, ent),
            ]
            .into_iter()
            .map(|(name, minutes, category)| {
                let mut row = template.clone();
                row.key = RankKey::Domain(name.into());
                row.label = RankLabel::Visible(name.into());
                row.parts = parts(&[(category, minutes)]);
                row.total = Duration::from_secs(minutes * 60);
                row
            })
            .collect();
        }
        RankingKind::Documents => {
            for row in &mut rows {
                let RankLabel::Visible(name) = &row.label else {
                    continue;
                };
                let minutes = if name.starts_with("timeline.rs") {
                    96
                } else if name.starts_with("main.rs") {
                    58
                } else if name.starts_with("周会") {
                    31
                } else {
                    15
                };
                row.total = Duration::from_secs(minutes * 60);
                if let Some(part) = row.parts.first_mut() {
                    part.total = row.total;
                }
            }
        }
        RankingKind::Mixed => return None,
    }
    Some(rows)
}

impl AppShell {
    pub(crate) fn configure_preview(
        &mut self,
        state: PreviewState,
        scroll_y: f32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.configure_selfreg_preview(cx);
        self.component_gallery = state == PreviewState::Components;
        self.templates_gallery = state == PreviewState::Templates;
        self.preview_scroll = crate::app::preview::initial_scroll_handle(scroll_y);
        self.rules_page().update(cx, |page, cx| {
            page.formatter = self.formatter;
            page.preview = true;
            page.preview_conflict = state == PreviewState::RulesConflict;
            page.preview_scroll = self.preview_scroll.clone();
            cx.notify();
        });
        let scenario = match state {
            PreviewState::TodayData(scenario) => Some(scenario),
            _ => None,
        };
        let first_day_of_week = if matches!(
            state,
            PreviewState::Week
                | PreviewState::WeekLoading
                | PreviewState::WeekEmpty
                | PreviewState::WeekError
        ) || self.formatter.language()
            == quartz_i18n::Language::SimplifiedChinese
        {
            wire::state::Weekday::Monday
        } else {
            wire::state::Weekday::Sunday
        };
        let first_weekday = weekday_from_protocol(first_day_of_week);
        let selected = if scenario == Some(TodayPreviewState::EmptyPast) {
            jiff::civil::date(2026, 11, 12)
        } else {
            self.today_page().read(cx).state.day.date()
        };
        let past = matches!(scenario, Some(TodayPreviewState::EmptyPast));
        let today = if matches!(
            state,
            PreviewState::Week
                | PreviewState::WeekLoading
                | PreviewState::WeekEmpty
                | PreviewState::WeekError
        ) {
            let week_start = crate::model::week::week_start_for(selected, first_weekday)
                .expect("preview week start");
            week_start
                .checked_add(jiff::ToSpan::days(PREVIEW_WEEK_TODAY_OFFSET))
                .expect("preview week today")
        } else if past {
            sample_day_date()
        } else {
            selected
        };
        let stop_reason = match scenario {
            Some(TodayPreviewState::Paused) => Some(StopReason::Paused),
            Some(TodayPreviewState::PersistenceFailed) => Some(StopReason::PersistenceFailed),
            _ => None,
        };
        if matches!(
            scenario,
            Some(
                TodayPreviewState::Loading
                    | TodayPreviewState::EmptyToday
                    | TodayPreviewState::EmptyPast
                    | TodayPreviewState::QueryFailed
            )
        ) {
            self.today_page().update(cx, |page, cx| {
                page.state.day = Day::empty(selected);
                cx.notify();
            });
        }
        if scenario == Some(TodayPreviewState::DatePicker) {
            self.today_page().update(cx, |page, cx| {
                page.state.calendar = Some(CalendarMonth::new(selected));
                cx.notify();
            });
        }

        self.rules_page().update(cx, |page, cx| {
            page.configure_rules_scenario(state, selected, window, cx)
        });
        let mut timeline_overlay = None;
        let mut settings_section = SettingsPreviewSection::All;
        match state {
            PreviewState::Rules
            | PreviewState::RulesCategories
            | PreviewState::RulesCategoryEdit
            | PreviewState::RulesConflict
            | PreviewState::RulesLoadFailed
            | PreviewState::RulesDetailFailed
            | PreviewState::RuleEditor
            | PreviewState::RuleEditorPreview
            | PreviewState::RuleImport
            | PreviewState::Unclassified
            | PreviewState::Progress => {}
            PreviewState::TodayWebsites => {
                self.today_page().update(cx, |page, cx| {
                    page.state.day = sample_live_day();
                    cx.notify();
                });
            }
            PreviewState::TodayAnnotations => {
                self.side_panel = Some(super::side_panel::SidePanel::Annotation);
                self.today_page().update(cx, |page, cx| {
                    page.configure_today_annotations_preview(false, cx)
                });
            }
            PreviewState::AnnotationEditor => {
                self.side_panel = Some(super::side_panel::SidePanel::Annotation);
                self.today_page().update(cx, |page, cx| {
                    page.configure_today_annotations_preview(true, cx)
                });
            }
            PreviewState::TimelineSelect => {
                self.today_page().update(cx, |page, cx| {
                    page.state.day = sample_live_day();
                    page.state.drag_mode = TimelineDragMode::Select;
                    cx.notify();
                });
                timeline_overlay = Some(PreviewTimelineOverlay::DragSelect(TimeSpan::new(
                    TimeOfDay::hm(10, 20),
                    TimeOfDay::hm(11, 5),
                )));
            }
            PreviewState::ClassifyMenu => {
                self.side_panel = None;
                timeline_overlay = Some(
                    self.today_page()
                        .update(cx, |page, cx| page.configure_classify_menu_preview(cx)),
                );
            }
            PreviewState::Week => {
                self.rules_page()
                    .update(cx, |page, cx| page.load_fixture_rules_and_categories(cx));
                let categories = self.categories.read(cx).model().categories().cloned();
                self.week_screen.update(cx, |page, cx| {
                    page.formatter = self.formatter;
                    page.categories = categories;
                    page.configure_week_preview(today, first_weekday);
                    cx.notify();
                });
            }
            PreviewState::WeekLoading => {
                self.week_screen.update(cx, |page, cx| {
                    page.configure_week_loading_preview(today, first_weekday);
                    cx.notify();
                });
            }
            PreviewState::WeekEmpty | PreviewState::WeekError => {
                let categories = self.categories.read(cx).model().categories().cloned();
                self.week_screen.update(cx, |page, cx| {
                    page.categories = categories;
                    page.configure_week_unavailable_preview(
                        today,
                        first_weekday,
                        state == PreviewState::WeekEmpty,
                    );
                    cx.notify();
                });
            }
            PreviewState::SettingsSaving | PreviewState::SettingsItemFailed => {
                self.settings_screen.update(cx, |page, cx| {
                    page.configure_settings_preview(
                        wire::settings::ResidentEnabled::Disabled,
                        first_day_of_week,
                        wire::settings::AutostartEnabled::Disabled,
                    );
                    let effect = page.settings.change_general(
                        crate::model::GeneralSettingChange::Autostart(
                            wire::settings::AutostartEnabled::Enabled,
                        ),
                    );
                    if state == PreviewState::SettingsItemFailed
                        && let crate::model::SettingsEffect::SaveSettings { generation, .. } =
                            effect
                    {
                        page.settings.apply_saved(
                            generation,
                            Err(LoadDataError::from(crate::link::RequestCoreError::Call {
                                source: quartz_pipe::CallCoreError::Protocol {
                                    kind: wire::ErrorKind::Internal,
                                },
                            })),
                        );
                    }

                    cx.notify();
                });
            }
            PreviewState::SettingsShortenConfirm => {
                self.settings_screen.update(cx, |page, cx| {
                    page.configure_settings_preview(
                        wire::settings::ResidentEnabled::Disabled,
                        first_day_of_week,
                        wire::settings::AutostartEnabled::Enabled,
                    );
                    let _ = page
                        .settings
                        .select_title_retention(wire::settings::TitleRetention::Days90);
                    settings_section = SettingsPreviewSection::Recording;

                    cx.notify();
                });
            }
            PreviewState::SettingsSelfreg
            | PreviewState::SettingsHotkeyRecording
            | PreviewState::SettingsHotkeyFailed
            | PreviewState::SettingsAddSource
            | PreviewState::SettingsSourceSecret => {
                self.settings_screen.update(cx, |page, cx| {
                    page.configure_settings_preview(
                        wire::settings::ResidentEnabled::Disabled,
                        first_day_of_week,
                        wire::settings::AutostartEnabled::Enabled,
                    );
                    settings_section = SettingsPreviewSection::Selfreg;
                    if state == PreviewState::SettingsHotkeyRecording {
                        page.selfreg_settings.capture = Some(wire::settings::HotkeyAction::Start);
                    }
                    if state == PreviewState::SettingsHotkeyFailed
                        && let Some(values) = &mut page.selfreg_settings.values
                        && let Some(binding) = values.hotkeys.immediate
                    {
                        values
                            .hotkey_status
                            .push(wire::settings::HotkeyRegistration {
                                action: wire::settings::HotkeyAction::Immediate,
                                binding,
                                result: wire::settings::HotkeyRegistrationResult::Failed {
                                    code: 1409,
                                },
                            });
                    }
                    if state == PreviewState::SettingsAddSource {
                        page.open_source_dialog(window, cx);
                        page.configure_source_draft_preview(window, cx);
                    }
                    if state == PreviewState::SettingsSourceSecret
                        && let Some(source) = page.selfreg_settings.sources.first()
                    {
                        page.selfreg_settings.dialog =
                            crate::model::selfreg::settings::SourceDialog::Secret {
                                source: source.id.clone(),
                                secret: wire::selfreg::OneTimeSourceSecret(
                                    "qz_sk_2_7f3a9c1e5b8d4f20a6e1c9b3d7f5a2e8".into(),
                                ),
                            };
                    }

                    cx.notify();
                });
            }
            PreviewState::SettingsLoadFailed => {
                self.settings_screen.update(cx, |page, cx| {
                    page.settings = fixture_settings_load_failed();

                    cx.notify();
                });
            }
            PreviewState::Settings => {
                self.settings_screen.update(cx, |page, cx| {
                    page.configure_settings_preview(
                        wire::settings::ResidentEnabled::Disabled,
                        first_day_of_week,
                        wire::settings::AutostartEnabled::Enabled,
                    );

                    cx.notify();
                });
            }
            PreviewState::SettingsResidentOff => {
                self.settings_screen.update(cx, |page, cx| {
                    page.configure_settings_preview(
                        wire::settings::ResidentEnabled::Disabled,
                        first_day_of_week,
                        wire::settings::AutostartEnabled::Enabled,
                    );

                    cx.notify();
                });
            }
            PreviewState::SettingsData => {
                self.settings_screen.update(cx, |page, cx| {
                    page.configure_settings_preview(
                        wire::settings::ResidentEnabled::Disabled,
                        first_day_of_week,
                        wire::settings::AutostartEnabled::Enabled,
                    );
                    page.settings
                        .set_delete_start(jiff::civil::date(2026, 11, 10), today);
                    page.settings
                        .set_delete_end(jiff::civil::date(2026, 11, 14), today);
                    settings_section = SettingsPreviewSection::Data;

                    cx.notify();
                });
            }
            PreviewState::SettingsDeleteConfirm => {
                self.settings_screen.update(cx, |page, cx| {
                    page.configure_settings_preview(
                        wire::settings::ResidentEnabled::Disabled,
                        first_day_of_week,
                        wire::settings::AutostartEnabled::Enabled,
                    );
                    let delete_start = jiff::civil::date(2026, 11, 10);
                    let delete_end = jiff::civil::date(2026, 11, 14);
                    page.settings.set_delete_start(delete_start, today);
                    page.settings.set_delete_end(delete_end, today);
                    page.settings.request_delete_range(today);
                    settings_section = SettingsPreviewSection::Data;

                    cx.notify();
                });
            }
            PreviewState::SettingsBrowser => {
                self.settings_screen.update(cx, |page, cx| {
                    page.configure_settings_preview(
                        wire::settings::ResidentEnabled::Disabled,
                        first_day_of_week,
                        wire::settings::AutostartEnabled::Enabled,
                    );
                    settings_section = SettingsPreviewSection::Browser;

                    cx.notify();
                });
            }
            PreviewState::SettingsAbout => {
                self.settings_screen.update(cx, |page, cx| {
                    page.configure_settings_preview(
                        wire::settings::ResidentEnabled::Disabled,
                        first_day_of_week,
                        wire::settings::AutostartEnabled::Enabled,
                    );
                    settings_section = SettingsPreviewSection::About;

                    cx.notify();
                });
            }
            PreviewState::Selfreg(_)
            | PreviewState::Policy(_)
            | PreviewState::Ruling(_)
            | PreviewState::Today
            | PreviewState::TodayDetails
            | PreviewState::TodayHover
            | PreviewState::TodayFullDay
            | PreviewState::TodayData(_)
            | PreviewState::TodayAppDetails
            | PreviewState::Templates
            | PreviewState::Components
            | PreviewState::Error(_) => {}
        }

        self.selfreg_page().update(cx, |page, cx| {
            page.active = self.page == super::Page::SelfReg;
            page.preview_scroll = self.preview_scroll.clone();
            page.enabled = self.selfreg_enabled;
            page.configure_focus_preview(state, window, cx);
            page.configure_policy_preview(state, window, cx);
            cx.notify();
        });

        self.settings_screen.update(cx, |page, cx| {
            page.settings_active_group = match settings_section {
                SettingsPreviewSection::All => 0,
                SettingsPreviewSection::Recording => 1,
                SettingsPreviewSection::Selfreg => 2,
                SettingsPreviewSection::Data => 3,
                SettingsPreviewSection::Browser => 4,
                SettingsPreviewSection::About => 5,
            };
            page.settings_scroll_target = match settings_section {
                SettingsPreviewSection::All | SettingsPreviewSection::Recording => None,
                _ => Some(page.settings_active_group),
            };
            page.preview = true;
            page.preview_item_failed = state == PreviewState::SettingsItemFailed;
            page.preview_scroll = self.preview_scroll.clone();
            cx.notify();
        });
        self.week_screen.update(cx, |page, cx| {
            page.preview = true;
            page.preview_scroll = self.preview_scroll.clone();
            cx.notify();
        });
        self.today_page().update(cx, |page, cx| {
            page.preview_scroll = self.preview_scroll.clone();
            page.preview = Some(PreviewDay {
                overview: today_overview(&page.state.day),
                snapshot: StateSnapshot {
                    ui_resident: wire::settings::ResidentEnabled::Disabled,
                    logical_date: today,
                    timed_policies: Default::default(),
                    foreground: None,
                    recording: stop_reason.is_none(),
                    stop_reason,
                    browser_streams: Vec::new(),
                    ui_language: if page.formatter.language()
                        == quartz_i18n::Language::SimplifiedChinese
                    {
                        wire::state::UiLanguage::SimplifiedChinese
                    } else {
                        wire::state::UiLanguage::English
                    },
                    locale: Some(LocaleSettings {
                        hour_cycle: wire::state::HourCycle::H24,
                        first_day_of_week,
                    }),
                },
                phase: if scenario == Some(TodayPreviewState::Loading) {
                    LoadPhase::Loading
                } else if scenario == Some(TodayPreviewState::Refreshing) {
                    LoadPhase::Refreshing
                } else {
                    LoadPhase::Ready
                },
                failure: (scenario == Some(TodayPreviewState::QueryFailed))
                    .then_some(LoadDataError::InvalidData),
                timeline_overlay,
            });
            cx.notify();
        });
    }

    fn configure_selfreg_preview(&mut self, cx: &mut Context<Self>) {
        if let Some(settings) = fixture_selfreg_settings(self.formatter) {
            self.selfreg_enabled = Some(settings.enabled());
            self.settings_screen.update(cx, |page, cx| {
                page.selfreg_settings = settings;
                cx.notify();
            });
        }
        self.selfreg_page().update(cx, |page, cx| {
            page.enabled = self.selfreg_enabled;
            page.selfreg.snapshot = fixture_selfreg_snapshot().ok();
            cx.notify();
        });
    }
}

impl<Focus> WeekScreen<Focus> {
    pub(super) fn configure_week_preview(
        &mut self,
        today: wire::topic::LocalDate,
        first_weekday: jiff::civil::Weekday,
    ) {
        let WeekEffect::Query {
            week_start,
            generation,
            ..
        } = self.week.open(today, first_weekday)
        else {
            unreachable!("opening WeekPage emits Query");
        };
        let follow_up = self.week.apply_loaded(
            generation,
            week_start,
            today,
            Ok(fixture_week_range_response(week_start)),
            self.categories.as_ref(),
        );
        debug_assert_eq!(follow_up, WeekEffect::None);
        if let Some(data) = self.week.preview_data_mut() {
            let shares = [
                (Some(80), Some(6)),
                (Some(73), Some(9)),
                (None, None),
                (Some(84), Some(5)),
                (Some(41), Some(22)),
                (Some(76), Some(8)),
                (None, None),
            ];
            for (day, (focus, distraction)) in data.days.iter_mut().zip(shares) {
                day.focus_share = focus.map(|value| {
                    crate::model::Share::of(
                        std::time::Duration::from_secs(value),
                        std::time::Duration::from_secs(100),
                    )
                });
                day.distraction_share = distraction.map(|value| {
                    crate::model::Share::of(
                        std::time::Duration::from_secs(value),
                        std::time::Duration::from_secs(100),
                    )
                });
            }
            let mut order: Vec<usize> = (0..data.categories.len()).collect();
            order.sort_by_key(|index| {
                data.categories
                    .get(*index)
                    .map(|category| match &category.name {
                        crate::model::CategoryName::Builtin(
                            crate::model::BuiltinCategory::Development,
                        ) => 0,
                        crate::model::CategoryName::Builtin(
                            crate::model::BuiltinCategory::Learning,
                        ) => 1,
                        crate::model::CategoryName::Builtin(
                            crate::model::BuiltinCategory::Communication,
                        ) => 2,
                        crate::model::CategoryName::Builtin(
                            crate::model::BuiltinCategory::Entertainment,
                        ) => 3,
                        crate::model::CategoryName::Custom(_) => 4,
                        _ => 5,
                    })
            });
            let categories = order
                .iter()
                .filter_map(|index| data.categories.get(*index).cloned())
                .collect();
            for day in &mut data.days {
                for segment in &mut day.segments {
                    if let Some(index) = order.iter().position(|index| *index == segment.category) {
                        segment.category = index;
                    }
                }
                day.segments.sort_by_key(|segment| segment.category);
            }
            data.categories = categories;
            for category in &mut data.categories {
                if category.name == crate::model::CategoryName::Custom("浏览".into()) {
                    category.name = crate::model::CategoryName::Custom(
                        self.formatter.text(Msg::PreviewCategoryBrowsing),
                    );
                }
            }
        }
    }

    pub(super) fn configure_week_unavailable_preview(
        &mut self,
        today: wire::topic::LocalDate,
        first_weekday: jiff::civil::Weekday,
        empty: bool,
    ) {
        let _ = self.week.open(today, first_weekday);
        let effect = if empty {
            self.week.previous_week(today)
        } else {
            self.week.reload(today)
        };
        let WeekEffect::Query {
            week_start,
            generation,
            ..
        } = effect
        else {
            return;
        };
        let result = if empty {
            let mut response = fixture_week_range_response(week_start);
            response.buckets.clear();
            Ok(response)
        } else {
            Err(LoadDataError::from(crate::link::RequestCoreError::Timeout))
        };
        let _ = self.week.apply_loaded(
            generation,
            week_start,
            today,
            result,
            self.categories.as_ref(),
        );
    }

    pub(super) fn configure_week_loading_preview(
        &mut self,
        today: wire::topic::LocalDate,
        first_weekday: jiff::civil::Weekday,
    ) {
        let WeekEffect::Query { generation, .. } = self.week.open(today, first_weekday) else {
            unreachable!("opening WeekPage emits Query");
        };
        let _ = self.week.apply_progress(
            generation,
            QueryProgress {
                done: PREVIEW_WEEK_PROGRESS_DONE,
                total: PREVIEW_WEEK_PROGRESS_TOTAL,
            },
        );
    }
}

fn parse_uuid(text: &str) -> wire::Uuid {
    text.parse().expect("preview fixture UUID is valid")
}

fn sample_day_date() -> wire::topic::LocalDate {
    jiff::civil::date(2026, 11, 16)
}

fn sample_day_start_utc_ms() -> i64 {
    sample_day_date()
        .at(0, 0, 0, 0)
        .to_zoned_datetime(jiff::tz::TimeZone::UTC)
        .expect("sample date at UTC midnight")
        .timestamp()
        .as_millisecond()
}

fn fixture_settings_load_failed() -> crate::model::SettingsPage {
    let mut page = crate::model::SettingsPage::new();
    if let crate::model::SettingsEffect::LoadSettings { generation } = page.open() {
        page.apply_loaded(generation, Err(LoadDataError::InvalidData));
    }
    page
}

fn fixture_selfreg_settings(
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
        (run.clone(), formatter.text(Msg::SampleFocusRunning)),
    ];
    card.objects = card.chains.clone();
    let source = serde_json::from_value(serde_json::json!({
            "id": "00000000-0000-4000-8000-000000000003", "name": formatter.text(Msg::SampleFocusPhoneSource),
            "scopes": { "kinds": ["start", "reserve", "report"], "objects": [run] },
            "rate": { "max_requests": 6, "window_seconds": 60 }, "enabled": true, "generation": 2, "created_at": 0, "rotated_at": null, "last_seen": 1796026320000i64
        })).ok()?;
    card.sources = vec![source];
    Some(card)
}

fn fixture_selfreg_snapshot() -> Result<wire::selfreg::SelfregSnapshot, serde_json::Error> {
    serde_json::from_value(
        serde_json::json!({ "instance_id": "preview", "version": 1, "enabled": true, "focus": [], "policies": [], "pending_count": 2, "logical_day": { "date": "2026-11-30", "start_utc_ms": 0, "end_utc_ms": 86400000 } }),
    )
}

fn fixture_data_info_response() -> wire::data::DataInfoResponse {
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

fn fixture_core_status_response() -> wire::status::CoreStatusResponse {
    wire::status::CoreStatusResponse {
        recording: true,
        stop_reason: None,
        database: wire::status::DatabaseState::Ok,
        browser_streams: Vec::new(),
        instance_id: wire::InstanceId("preview-core-instance".to_owned()),
        core_version: wire::CoreVersion(env!("CARGO_PKG_VERSION").to_owned()),
    }
}

fn fixture_browser_hosts_response() -> wire::browser_hosts::BrowserHostsStatusResponse {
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

fn category_ref_dev() -> wire::query::CategoryRef {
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

fn category_ref_learning() -> wire::query::CategoryRef {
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

fn category_ref_entertainment() -> wire::query::CategoryRef {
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

fn fixture_categories_response() -> wire::categories::CategoriesListResponse {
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

fn fixture_rule_tree_responses() -> Vec<wire::rules::RuleSetsTreeResponse> {
    let versions = wire::query::QueryVersions(PREVIEW_RULES_VERSION.to_owned());
    vec![
        wire::rules::RuleSetsTreeResponse {
            kind: wire::rules::RuleKind::Classification,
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
            kind: wire::rules::RuleKind::Extraction,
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
            kind: wire::rules::RuleKind::Privacy,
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

fn fixture_user_set_detail_response() -> wire::rules::RuleSetsGetResponse {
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

fn fixture_rule_editor_invalid_text() -> String {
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

fn fixture_rule_editor_valid_text() -> String {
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

fn fixture_rule_preview_response(day_start: i64) -> wire::rules::RulesPreviewResponse {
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

fn fixture_unclassified_website_response() -> wire::query::QueryUnclassifiedResponse {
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

fn fixture_unclassified_response() -> wire::query::QueryUnclassifiedResponse {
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

fn fixture_annotations_response(day_start: i64) -> wire::annotations::QueryAnnotationsResponse {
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

fn sample_live_apps() -> [wire::query::ApplicationRef; 4] {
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

fn sample_live_day() -> Day {
    sample_live_day_with_websites(Vec::new())
}

fn sample_live_day_with_websites(websites: Vec<wire::query::WebsiteRank>) -> Day {
    use crate::model::RankingKind;
    let day = crate::sample::SampleDay::new().day;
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
fn fixture_preview_websites() -> Vec<wire::query::WebsiteRank> {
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

fn fixture_selected_segment_details(day: &Day) -> OpenDetails {
    let segment_id = crate::sample::SampleDay::new().details_segment;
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

fn fixture_week_range_response(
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

impl super::settings_screen::SettingsScreen {
    pub(super) fn configure_settings_preview(
        &mut self,
        resident: wire::settings::ResidentEnabled,
        first_day_of_week: wire::state::Weekday,
        autostart: wire::settings::AutostartEnabled,
    ) {
        let crate::model::SettingsEffect::LoadSettings { generation } = self.settings.open() else {
            unreachable!("opening SettingsPage emits LoadSettings");
        };
        let ui_language = if self.formatter.language() == quartz_i18n::Language::SimplifiedChinese {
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

impl RulesScreen {
    fn configure_rules_scenario(
        &mut self,
        state: PreviewState,
        selected: wire::topic::LocalDate,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match state {
            PreviewState::Rules => {
                self.configure_rules_preview(cx);
            }
            PreviewState::RulesCategories => {
                self.configure_rules_categories_preview(window, cx);
                self.categories.update(cx, |store, cx| {
                    store.preview_edit(|model| model.close_category_editor(), cx)
                });
                cx.emit(RulesEvent::CategoryPanel(false));
            }
            PreviewState::RulesCategoryEdit => {
                self.load_fixture_rules_and_categories(cx);
                self.state.rules.set_active_tab(RulesTab::Categories);
                self.categories.update(cx, |store, cx| {
                    store.preview_edit(|model| model.toggle_archived_visibility(), cx)
                });
                self.categories.update(cx, |store, cx| {
                    store.preview_edit(
                        |model| model.begin_edit_category(&parse_uuid(CAT_RESEARCH_UUID)),
                        cx,
                    )
                });
                cx.emit(RulesEvent::CategoryPanel(true));
                self.categories.update(cx, |store, cx| {
                    store.sync_category_name_input("Research", String::new(), window, cx)
                });
            }
            PreviewState::RulesConflict => {
                self.configure_rules_preview(cx);
            }
            PreviewState::RulesLoadFailed => {
                self.load_fixture_rules_and_categories(cx);
                if let RulesEffect::LoadTree { generation } = self.state.rules.reload_tree() {
                    let _ = self.state.rules.apply_tree_loaded(
                        generation,
                        Err(LoadDataError::from(
                            crate::link::RequestCoreError::Disconnected,
                        )),
                    );
                }
            }
            PreviewState::RulesDetailFailed => {
                self.load_fixture_rules_and_categories(cx);
                if let RulesEffect::LoadDetail { generation, .. } = self.state.rules.open_selected()
                {
                    self.state
                        .rules
                        .apply_detail_loaded(generation, Err(LoadDataError::InvalidData));
                }
            }
            PreviewState::RuleEditor => {
                self.configure_rule_editor_preview(false, selected, cx);
            }
            PreviewState::RuleEditorPreview => {
                self.configure_rule_editor_preview(true, selected, cx);
            }
            PreviewState::RuleImport => {
                self.configure_rule_import_preview(cx);
            }
            PreviewState::Unclassified => {
                self.configure_unclassified_preview(selected, cx);
            }
            PreviewState::Progress => {
                self.configure_progress_preview(selected, cx);
            }
            _ => {}
        }
    }
    fn load_fixture_rules_and_categories(&mut self, cx: &mut Context<Self>) {
        let RulesEffect::LoadTree {
            generation: tree_generation,
        } = self.state.rules.open()
        else {
            unreachable!("opening RulesPage emits LoadTree");
        };
        self.categories.update(cx, |store, cx| {
            store.load_preview(fixture_categories_response(), cx)
        });
        let _ = self
            .state
            .rules
            .apply_tree_loaded(tree_generation, Ok(fixture_rule_tree_responses()));
        let RulesEffect::LoadDetail { generation, .. } =
            self.state.rules.select(PREVIEW_USER_SET_KEY.to_owned())
        else {
            unreachable!("selecting user rule set emits LoadDetail");
        };
        self.state
            .rules
            .apply_detail_loaded(generation, Ok(fixture_user_set_detail_response()));
    }

    fn configure_rules_preview(&mut self, cx: &mut Context<Self>) {
        self.load_fixture_rules_and_categories(cx);
        self.state.rules.set_active_tab(RulesTab::RuleSets);
    }

    fn configure_rules_categories_preview(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.load_fixture_rules_and_categories(cx);
        self.state.rules.set_active_tab(RulesTab::Categories);
        self.categories.update(cx, |store, cx| {
            store.preview_edit(|model| model.toggle_archived_visibility(), cx)
        });
        self.categories.update(cx, |store, cx| {
            store.preview_edit(
                |model| model.begin_create_category(parse_uuid(CAT_NEW_UUID)),
                cx,
            )
        });
        cx.emit(RulesEvent::CategoryPanel(true));
        let placeholder = self
            .formatter
            .text(Msg::RulesCategoriesEditorNamePlaceholder);
        self.categories.update(cx, |store, cx| {
            store.sync_category_name_input("", placeholder, window, cx)
        });
    }

    fn configure_rule_editor_preview(
        &mut self,
        with_preview_results: bool,
        today: wire::topic::LocalDate,
        cx: &mut Context<Self>,
    ) {
        self.load_fixture_rules_and_categories(cx);
        self.state.rules.set_active_tab(RulesTab::RuleSets);
        let RuleEditorEffect::ExportText {
            generation: load_gen,
            ..
        } = self.state.rule_editor.open_edit(
            PREVIEW_USER_SET_KEY.to_owned(),
            wire::rules::RuleKind::Classification,
            PREVIEW_USER_SET_VERSION,
        )
        else {
            unreachable!("open_edit emits ExportText");
        };
        let text = if with_preview_results {
            fixture_rule_editor_valid_text()
        } else {
            fixture_rule_editor_invalid_text()
        };
        let RuleEditorEffect::Validate {
            generation: val_gen,
            ..
        } = self.state.rule_editor.apply_export_loaded(
            load_gen,
            Ok(wire::rules::RulesTextExportResponse {
                text,
                versions: wire::query::QueryVersions(PREVIEW_RULES_VERSION.to_owned()),
            }),
        )
        else {
            unreachable!("apply_export_loaded emits Validate");
        };
        if with_preview_results {
            self.state.rule_editor.apply_validation_finished(
                val_gen,
                Ok(wire::rules::RulesTextValidateResponse {
                    valid: true,
                    diagnostics: Vec::new(),
                    truncated: false,
                }),
            );
            let RuleEditorEffect::Preview {
                buffer_generation,
                preview_generation,
                ..
            } = self.state.rule_editor.request_preview(today)
            else {
                unreachable!("validated rule editor emits Preview");
            };
            self.state.rule_editor.apply_preview_finished(
                buffer_generation,
                preview_generation,
                Ok(fixture_rule_preview_response(sample_day_start_utc_ms())),
            );
        } else {
            self.state.rule_editor.apply_validation_finished(
                val_gen,
                Ok(wire::rules::RulesTextValidateResponse {
                    valid: false,
                    diagnostics: vec![wire::rules::RuleDiagnostic {
                        code: "E-RULE-FIELD".to_owned(),
                        path: "rule[0].when[0].field".to_owned(),
                        location: Some(wire::rules::RuleDiagnosticLocation {
                            line: 16,
                            column: 13,
                        }),
                        params: BTreeMap::from([("field".to_owned(), "web.domian".to_owned())]),
                    }],
                    truncated: false,
                }),
            );
        }
        self.state.rule_editor_text_input.mark_dirty();
    }

    fn configure_rule_import_preview(&mut self, cx: &mut Context<Self>) {
        self.load_fixture_rules_and_categories(cx);
        self.state.rules.set_active_tab(RulesTab::RuleSets);
        self.state.rule_import.open();
        let RuleImportEffect::ScheduleValidate { generation } = self
            .state
            .rule_import
            .set_text(fixture_rule_editor_valid_text(), self.state.rules.tree())
        else {
            unreachable!("pasted rule set with valid key schedules validation");
        };
        let RuleImportEffect::Validate { generation, .. } =
            self.state.rule_import.trigger_validate(generation)
        else {
            unreachable!("trigger_validate emits Validate");
        };
        self.state.rule_import.apply_validation_finished(
            generation,
            Ok(wire::rules::RulesTextValidateResponse {
                valid: true,
                diagnostics: Vec::new(),
                truncated: false,
            }),
        );
        self.state.rule_import_text_input.mark_dirty();
    }

    fn configure_unclassified_preview(
        &mut self,
        today: wire::topic::LocalDate,
        cx: &mut Context<Self>,
    ) {
        self.load_fixture_rules_and_categories(cx);
        self.state.rules.set_active_tab(RulesTab::Unclassified);
        let _ = self
            .state
            .unclassified
            .set_group_by(wire::query::UnclassifiedGroupBy::Website, today);
        let UnclassifiedEffect::Query {
            range, generation, ..
        } = self.state.unclassified.open(today)
        else {
            unreachable!("opening UnclassifiedQueue emits Query");
        };
        self.state.unclassified.apply_loaded(
            generation,
            range,
            Ok(fixture_unclassified_website_response()),
        );
        self.state.unclassified_search_input.mark_dirty();
    }

    fn configure_progress_preview(
        &mut self,
        today: wire::topic::LocalDate,
        cx: &mut Context<Self>,
    ) {
        self.load_fixture_rules_and_categories(cx);
        self.state.rules.set_active_tab(RulesTab::Unclassified);
        let UnclassifiedEffect::Query { generation, .. } = self.state.unclassified.open(today)
        else {
            unreachable!("opening UnclassifiedQueue emits Query");
        };
        let _ = self.state.unclassified.apply_progress(
            generation,
            wire::Progress {
                id: wire::RequestId(0),
                done: PREVIEW_PROGRESS_DONE,
                total: PREVIEW_PROGRESS_TOTAL,
                unclassified: Some(Box::new(fixture_unclassified_response())),
            },
        );
        self.state.unclassified_search_input.mark_dirty();
    }
}

impl super::today_screen::TodayScreen {
    /// Computes plot-aligned coordinates for timeline preview overlays once GPUI reports bounds.
    pub(super) fn sync_preview_plot_overlays(
        &mut self,
        origin_x: f32,
        origin_y: f32,
        width: f32,
        cx: &mut Context<Self>,
    ) {
        if !width.is_finite() || width <= 0. {
            return;
        }
        let Some(overlay) = self
            .preview
            .as_ref()
            .and_then(|preview| preview.timeline_overlay)
        else {
            return;
        };
        let view = self.state.view();
        match overlay {
            PreviewTimelineOverlay::DragSelect(span) => {
                let Some(placement) = view.place(span) else {
                    return;
                };
                let anchor_x = origin_x + placement.left * width;
                let current_x = origin_x + (placement.left + placement.width) * width;
                let mut gesture = RangeSelectGesture::new(anchor_x, view);
                let _ = gesture.move_to(current_x);
                if self.state.range_select != Some(gesture) {
                    self.state.range_select = Some(gesture);
                    cx.notify();
                }
            }
            PreviewTimelineOverlay::ClassifyMenu {
                span,
                range,
                segment,
            } => {
                let Some(placement) = view.place(span) else {
                    return;
                };
                let menu_x = origin_x + placement.left * width + 16.;
                let menu_y = origin_y + CLASSIFY_MENU_PLOT_OFFSET_Y;
                let menu = SegmentContextMenu::new(
                    range,
                    point(px(menu_x), px(menu_y)),
                    self.state
                        .day
                        .segment(segment)
                        .and_then(|segment| segment.domain.as_deref()),
                );
                if self.state.segment_menu.as_ref() != Some(&menu) {
                    self.state.segment_menu = Some(menu);
                    cx.notify();
                }
            }
        }
    }

    pub(super) fn configure_today_annotations_preview(
        &mut self,
        open_create_error: bool,
        cx: &mut Context<Self>,
    ) {
        self.side_panel = Some(super::side_panel::SidePanel::Annotation);
        self.state.day = sample_live_day();
        self.category_store().update(cx, |store, cx| {
            store.load_preview(
                {
                    let mut response = fixture_categories_response();
                    for category in &mut response.entities {
                        if category.uuid == parse_uuid(CAT_BROWSE_UUID) {
                            category.name = Some(self.formatter.text(Msg::PreviewCategoryBrowsing));
                        }
                    }
                    response
                },
                cx,
            );
            cx.notify();
        });
        self.state.details = Some(fixture_selected_segment_details(&self.state.day));

        let ctx = self
            .state
            .day
            .live_time_context()
            .expect("sample live day provides time context");
        let day_start = ctx.bounds.start;
        let _ = self
            .state
            .annotation_editor
            .set_day_context(Some(ctx), crate::model::PageVisibility::Hidden);
        let AnnotationEditorEffect::Query {
            date, generation, ..
        } = self.state.annotation_editor.load_if_needed()
        else {
            unreachable!("opening annotations panel emits Query");
        };
        self.state.annotation_editor.apply_loaded(
            generation,
            date,
            Ok({
                let mut response = fixture_annotations_response(day_start);
                for (item, (label, note)) in response.entities.iter_mut().zip([
                    (
                        Msg::PreviewAnnotationLunch,
                        Some(Msg::PreviewAnnotationDiscussion),
                    ),
                    (Msg::PreviewAnnotationTalk, None),
                    (Msg::PreviewAnnotationReboot, None),
                ]) {
                    item.label = Some(self.formatter.text(label));
                    item.note = note.map(|message| self.formatter.text(message));
                }
                response
            }),
        );

        if open_create_error {
            self.state.annotation_editor.open_create(
                UtcRange {
                    start: day_start + 15 * HOUR_MS + 12 * MINUTE_MS,
                    end: day_start + 15 * HOUR_MS + 32 * MINUTE_MS,
                },
                Some(parse_uuid(CAT_LEARN_UUID)),
            );
            self.state
                .annotation_editor
                .set_kind(wire::annotations::AnnotationKind::OfflineActivity);
            self.state
                .annotation_editor
                .set_label_input(self.formatter.text(Msg::PreviewAnnotationReading));
            self.state
                .annotation_editor
                .set_end_input("15:05".to_owned());
            let _ = self.state.annotation_editor.submit(|| None);
            self.state.annotation_inputs.mark_dirty();
        }
    }

    pub(super) fn configure_classify_menu_preview(
        &mut self,
        cx: &mut Context<Self>,
    ) -> PreviewTimelineOverlay {
        self.state.day = sample_live_day();
        self.category_store().update(cx, |store, cx| {
            let mut categories = fixture_categories_response();
            categories
                .entities
                .retain(|category| category.builtin_key.is_some());
            store.load_preview(categories, cx);
            cx.notify();
        });
        let _ = self.state.annotation_editor.set_day_context(
            self.state.day.live_time_context(),
            crate::model::PageVisibility::Hidden,
        );
        self.state.details = None;
        self.side_panel = None;

        let segment = self
            .state
            .day
            .segment(crate::sample::SampleDay::new().details_segment)
            .expect("classify sample segment exists");
        let span = segment.span;
        let range = self
            .state
            .day
            .utc_range(span)
            .expect("live day converts segment span to UTC range");
        self.state.segment_menu = Some(SegmentContextMenu::new(
            range,
            point(px(CLASSIFY_MENU_FALLBACK_X), px(CLASSIFY_MENU_FALLBACK_Y)),
            segment.domain.as_deref(),
        ));
        PreviewTimelineOverlay::ClassifyMenu {
            span,
            range,
            segment: segment.id,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{
        AnnotationCategoryDisplay, AnnotationEditor, CategoryCatalog, ImportAction, ImportTarget,
        LoadProgress, LoadState, NodeEnablement, PreviewState as RulePreviewState, ProgressUpdate,
        RuleEditor, RuleImport, RulesPage, UnclassifiedEntityLabel, UnclassifiedQueue,
        ValidateAnnotationDraftError, ValidateAnnotationTimeError, ValidationState,
        resolve_annotation_category,
    };

    #[test]
    fn unclassified_website_preview_has_domain_rule_prefills_without_sentinels() {
        let mut queue = UnclassifiedQueue::new();
        let UnclassifiedEffect::Query {
            request,
            range,
            generation,
        } = queue.set_group_by(wire::query::UnclassifiedGroupBy::Website, sample_day_date())
        else {
            panic!("website grouping queries");
        };
        assert_eq!(request.group_by, wire::query::UnclassifiedGroupBy::Website);
        queue.apply_loaded(
            generation,
            range,
            Ok(fixture_unclassified_website_response()),
        );
        let LoadState::Ready(list) = queue.state() else {
            panic!("website preview ready");
        };
        assert_eq!(list.items.len(), 3);
        for row in &list.items {
            assert_eq!(row.kind, crate::model::UnclassifiedEntityKind::Website);
            assert!(row.app_id.is_none());
            let UnclassifiedEntityLabel::Visible(domain) = &row.label else {
                panic!("visible domain");
            };
            assert!(!matches!(
                domain.as_str(),
                wire::browser::INTERNAL_BROWSER_DOMAIN | wire::browser::LOCAL_FILE_BROWSER_DOMAIN
            ));
            let prefill = row.prefill.as_ref().expect("website rule prefill");
            assert_eq!(prefill.conditions.len(), 1);
            let condition = prefill.conditions.first().expect("domain condition");
            assert_eq!(condition.field, "web.domain");
            assert_eq!(condition.op, "domain_suffix");
            assert_eq!(&condition.value, domain);
        }
    }

    #[test]
    fn m4_rules_and_categories_fixtures_satisfy_scenario_invariants() {
        let mut page = RulesPage::new();
        let RulesEffect::LoadTree {
            generation: tree_generation,
        } = page.open()
        else {
            panic!("open emits LoadTree");
        };
        let mut categories = crate::model::categories::Categories::new();
        let crate::model::categories::CategoryEffect::LoadCategories { generation } =
            categories.reload_categories()
        else {
            panic!("load categories");
        };
        categories.apply_categories_loaded(generation, Ok(fixture_categories_response()));
        let _ = page.apply_tree_loaded(tree_generation, Ok(fixture_rule_tree_responses()));
        let RulesEffect::LoadDetail { generation, .. } =
            page.select(PREVIEW_USER_SET_KEY.to_owned())
        else {
            panic!("select emits LoadDetail");
        };
        page.apply_detail_loaded(generation, Ok(fixture_user_set_detail_response()));

        let tree = page.tree().expect("tree loaded");
        let builtin = tree
            .find("builtin.classification")
            .expect("builtin root present");
        assert!(
            builtin.override_marker.is_overridden(),
            "builtin classification set displays override marker"
        );
        let disabled = tree
            .find("user.weekend-mode")
            .expect("disabled user set present");
        assert_eq!(disabled.enablement, NodeEnablement::Disabled);
        assert_eq!(page.selected_key(), Some(PREVIEW_USER_SET_KEY));
        let LoadState::Ready(detail) = page.detail_state() else {
            panic!("selected user set detail loaded");
        };
        assert_eq!(detail.entries.len(), 4);
        assert!(
            detail
                .entries
                .iter()
                .any(|entry| entry.entry_kind == wire::rules::RuleEntryKind::Override)
        );
        assert!(
            detail
                .entries
                .iter()
                .any(|entry| entry.state == wire::rules::RuleEntryState::Disabled)
        );

        let catalog = categories.categories().expect("categories loaded");
        assert_eq!(catalog.archived_items().len(), 1);
        categories.toggle_archived_visibility();
        assert_eq!(categories.visible_archived_categories().len(), 1);
        categories.begin_create_category(parse_uuid(CAT_NEW_UUID));
        assert!(categories.category_editor().is_some());
    }

    #[test]
    fn m4_rule_editor_import_and_unclassified_fixtures_satisfy_invariants() {
        let mut page = RulesPage::new();
        let RulesEffect::LoadTree {
            generation: tree_generation,
        } = page.open()
        else {
            panic!("open");
        };
        let _ = page.apply_tree_loaded(tree_generation, Ok(fixture_rule_tree_responses()));

        // Rule editor with 1 diagnostic.
        let mut invalid_editor = RuleEditor::new();
        let RuleEditorEffect::ExportText { generation, .. } = invalid_editor.open_edit(
            PREVIEW_USER_SET_KEY.to_owned(),
            wire::rules::RuleKind::Classification,
            PREVIEW_USER_SET_VERSION,
        ) else {
            panic!("open_edit");
        };
        let RuleEditorEffect::Validate {
            generation: val_gen,
            ..
        } = invalid_editor.apply_export_loaded(
            generation,
            Ok(wire::rules::RulesTextExportResponse {
                text: fixture_rule_editor_invalid_text(),
                versions: wire::query::QueryVersions(PREVIEW_RULES_VERSION.to_owned()),
            }),
        )
        else {
            panic!("export");
        };
        invalid_editor.apply_validation_finished(
            val_gen,
            Ok(wire::rules::RulesTextValidateResponse {
                valid: false,
                diagnostics: vec![wire::rules::RuleDiagnostic {
                    code: "E-RULE-FIELD".to_owned(),
                    path: "rule[0].when[0].field".to_owned(),
                    location: Some(wire::rules::RuleDiagnosticLocation {
                        line: 14,
                        column: 13,
                    }),
                    params: BTreeMap::new(),
                }],
                truncated: false,
            }),
        );
        assert!(matches!(
            invalid_editor.session().expect("session").validation,
            ValidationState::Invalid {
                ref diagnostics, ..
            } if diagnostics.len() == 1
        ));

        // Rule editor with clean validate + preview results incl. hidden-title sample.
        let mut preview_editor = RuleEditor::new();
        let RuleEditorEffect::ExportText { generation, .. } = preview_editor.open_edit(
            PREVIEW_USER_SET_KEY.to_owned(),
            wire::rules::RuleKind::Classification,
            PREVIEW_USER_SET_VERSION,
        ) else {
            panic!("open_edit");
        };
        let RuleEditorEffect::Validate {
            generation: val_gen,
            ..
        } = preview_editor.apply_export_loaded(
            generation,
            Ok(wire::rules::RulesTextExportResponse {
                text: fixture_rule_editor_valid_text(),
                versions: wire::query::QueryVersions(PREVIEW_RULES_VERSION.to_owned()),
            }),
        )
        else {
            panic!("export");
        };
        preview_editor.apply_validation_finished(
            val_gen,
            Ok(wire::rules::RulesTextValidateResponse {
                valid: true,
                diagnostics: Vec::new(),
                truncated: false,
            }),
        );
        let RuleEditorEffect::Preview {
            buffer_generation,
            preview_generation,
            ..
        } = preview_editor.request_preview(sample_day_date())
        else {
            panic!("request_preview");
        };
        preview_editor.apply_preview_finished(
            buffer_generation,
            preview_generation,
            Ok(fixture_rule_preview_response(sample_day_start_utc_ms())),
        );
        let RulePreviewState::Ready(preview) = &preview_editor.session().expect("session").preview
        else {
            panic!("preview ready");
        };
        assert!(!preview.rules.is_empty());
        assert!(!preview.totals.before.categories.is_empty());
        assert!(!preview.totals.after.categories.is_empty());
        assert!(preview.samples.iter().any(|sample| matches!(
            &sample.after,
            wire::rules::RulePreviewOutput::Extraction { extraction }
                if extraction == &wire::query::TitleExtraction::default()
        )));

        // Paste import targeting replace existing.
        let mut import = RuleImport::new();
        import.open();
        let _ = import.set_text(fixture_rule_editor_valid_text(), page.tree());
        assert!(matches!(
            import.session().expect("import session").target,
            ImportTarget::Resolved(ref plan)
                if plan.key == PREVIEW_USER_SET_KEY
                    && plan.action
                        == ImportAction::Replace {
                            base_version: PREVIEW_USER_SET_VERSION
                        }
        ));

        // Four visible applications and three protected applications render as five rows.
        let mut queue = UnclassifiedQueue::new();
        let UnclassifiedEffect::Query {
            range, generation, ..
        } = queue.open(sample_day_date())
        else {
            panic!("open unclassified");
        };
        queue.apply_loaded(generation, range, Ok(fixture_unclassified_response()));
        assert_eq!(queue.group_by(), wire::query::UnclassifiedGroupBy::App);
        let LoadState::Ready(list) = queue.state() else {
            panic!("unclassified ready");
        };
        assert_eq!(list.items.len(), 7);
        let hidden: Vec<_> = list
            .items
            .iter()
            .filter(|row| row.label == UnclassifiedEntityLabel::HiddenApp)
            .collect();
        assert_eq!(hidden.len(), 3);
        assert_eq!(
            hidden.iter().map(|row| row.active_ms).sum::<i64>(),
            12 * MINUTE_MS
        );

        assert!(!list.truncated);
        assert!(
            list.items
                .iter()
                .any(|row| row.label == UnclassifiedEntityLabel::HiddenApp)
        );

        // Progress preview: unclassified tab loading with 120/365 progress.
        let mut loading_queue = UnclassifiedQueue::new();
        let UnclassifiedEffect::Query { generation, .. } = loading_queue.open(sample_day_date())
        else {
            panic!("open unclassified for progress preview");
        };
        assert_eq!(
            loading_queue.apply_progress(
                generation,
                wire::Progress {
                    id: wire::RequestId(0),
                    done: PREVIEW_PROGRESS_DONE,
                    total: PREVIEW_PROGRESS_TOTAL,
                    unclassified: Some(Box::new(fixture_unclassified_response())),
                },
            ),
            ProgressUpdate::Applied
        );
        assert!(matches!(loading_queue.state(), LoadState::Loading));
        assert_eq!(loading_queue.partial(), Some(list));
        assert_eq!(
            loading_queue.progress(),
            LoadProgress::Counting {
                done: PREVIEW_PROGRESS_DONE,
                total: PREVIEW_PROGRESS_TOTAL,
            }
        );
    }

    #[test]
    fn m4_today_annotations_editor_and_timeline_fixtures_satisfy_invariants() {
        let day = sample_live_day();
        let ctx = day.live_time_context().expect("live day time context");
        let segment = day
            .segment(CLASSIFY_SEGMENT_ID)
            .expect("classify segment present");
        assert_eq!(
            segment.span,
            TimeSpan::new(TimeOfDay::hm(16, 12), TimeOfDay::hm(16, 27))
        );
        let details = fixture_selected_segment_details(&day);
        let PanelContent::Live(panel) = details.content else {
            panic!("live details fixture");
        };
        let DetailPhase::Ready(data) = panel.phase else {
            panic!("ready browser details");
        };
        let interval = data.intervals.first().expect("browser interval");
        assert_eq!(interval.app.as_deref(), Some("Microsoft Edge"));
        assert_eq!(
            interval.domain,
            Some(crate::model::RankLabel::Visible("github.com".into()))
        );

        let catalog =
            CategoryCatalog::from_protocol(fixture_categories_response()).expect("catalog");
        let mut annotations = AnnotationEditor::new();
        let _ =
            annotations.set_day_context(Some(ctx.clone()), crate::model::PageVisibility::Hidden);
        let AnnotationEditorEffect::Query {
            date, generation, ..
        } = annotations.load_if_needed()
        else {
            panic!("open annotations");
        };
        annotations.apply_loaded(
            generation,
            date,
            Ok(fixture_annotations_response(ctx.bounds.start)),
        );
        let list = annotations.list().expect("annotations list ready");
        assert_eq!(list.items.len(), 3);
        let lunch = list
            .items
            .iter()
            .find(|item| item.kind == wire::annotations::AnnotationKind::OfflineActivity)
            .expect("offline activity");
        assert_eq!(
            ctx.format_endpoint_hm(lunch.range.start, crate::model::EndpointRole::Start),
            "12:08"
        );
        assert_eq!(
            ctx.format_endpoint_hm(lunch.range.end, crate::model::EndpointRole::End),
            "12:52"
        );
        assert!(list.items.iter().all(|row| {
            row.category.as_ref().is_none_or(|cat| {
                resolve_annotation_category(cat, Some(&catalog))
                    != AnnotationCategoryDisplay::Missing
            })
        }));

        annotations.open_create(
            UtcRange {
                start: ctx.bounds.start + 14 * HOUR_MS,
                end: ctx.bounds.start + 14 * HOUR_MS + 45 * MINUTE_MS,
            },
            Some(parse_uuid(CAT_DEV_UUID)),
        );
        annotations.set_end_input("13:30".to_owned());
        assert_eq!(annotations.submit(|| None), AnnotationEditorEffect::None);
        assert_eq!(
            annotations.draft().and_then(|draft| draft.validation_error),
            Some(ValidateAnnotationDraftError::Time {
                source: ValidateAnnotationTimeError::EndNotAfterStart,
            })
        );
    }

    #[test]
    fn week_preview_fixtures_include_zero_activity_day_future_day_and_loading_progress() {
        use crate::model::{WEEK_DAY_COUNT, WeekDayKind, WeekLoadState, WeekPage};

        let catalog =
            CategoryCatalog::from_protocol(fixture_categories_response()).expect("catalog");
        let week_start =
            crate::model::week::week_start_for(sample_day_date(), jiff::civil::Weekday::Monday)
                .expect("week start");
        let today = week_start
            .checked_add(jiff::ToSpan::days(PREVIEW_WEEK_TODAY_OFFSET))
            .expect("preview today");

        let mut week = WeekPage::new();
        let WeekEffect::Query {
            week_start: query_start,
            generation,
            ..
        } = week.open(today, jiff::civil::Weekday::Monday)
        else {
            panic!("opening week emits query");
        };
        assert_eq!(
            week.apply_loaded(
                generation,
                query_start,
                today,
                Ok(fixture_week_range_response(query_start)),
                Some(&catalog),
            ),
            WeekEffect::None
        );
        let WeekLoadState::Ready(data) = week.state() else {
            panic!("week fixture ready");
        };
        assert_eq!(data.days.len(), WEEK_DAY_COUNT);
        assert_eq!(today, jiff::civil::date(2026, 11, 21));
        assert_eq!(
            data.days.first().expect("Monday").active,
            std::time::Duration::from_secs(447 * 60)
        );
        assert_eq!(
            data.total_active,
            std::time::Duration::from_secs((32 * 60 + 3) * 60)
        );
        let zero_day = data.days.get(2).expect("zero-activity day");
        assert_eq!(zero_day.kind, WeekDayKind::Observed);
        assert!(zero_day.active.is_zero());
        assert_eq!(zero_day.focus_share, None);
        assert_eq!(zero_day.distraction_share, None);

        let future_day = data.days.get(6).expect("future day");
        assert_eq!(future_day.kind, WeekDayKind::Future);
        assert!(future_day.active.is_zero());
        assert_eq!(future_day.focus_share, None);

        let mut loading = WeekPage::new();
        let WeekEffect::Query { generation, .. } =
            loading.open(today, jiff::civil::Weekday::Monday)
        else {
            panic!("opening loading week emits query");
        };
        assert_eq!(
            loading.apply_progress(
                generation,
                QueryProgress {
                    done: PREVIEW_WEEK_PROGRESS_DONE,
                    total: PREVIEW_WEEK_PROGRESS_TOTAL,
                },
            ),
            ProgressUpdate::Applied
        );
        assert!(matches!(loading.state(), WeekLoadState::Loading));
        assert_eq!(
            loading.progress(),
            LoadProgress::Counting {
                done: PREVIEW_WEEK_PROGRESS_DONE,
                total: PREVIEW_WEEK_PROGRESS_TOTAL,
            }
        );
    }

    #[test]
    fn settings_load_failure_fixture_has_no_cached_values() {
        let page = fixture_settings_load_failed();
        assert!(matches!(
            page.state(),
            crate::model::SettingsLoadState::Failed(_)
        ));
        assert!(page.values().is_none());
        assert!(page.general_error().is_none());
    }

    #[test]
    fn settings_selfreg_fixture_has_sources_hotkeys_and_pending_badge() {
        for language in [
            quartz_i18n::Language::SimplifiedChinese,
            quartz_i18n::Language::English,
        ] {
            let card = fixture_selfreg_settings(Formatter::new(language))
                .expect("valid self-control fixture");
            assert!(card.enabled());
            assert!(!card.loading);
            let source = card.sources.first().expect("external source");
            assert_eq!(source.generation.0, 2);
            assert_eq!(source.rate.max_requests.get(), 6);
            assert!(
                source
                    .scopes
                    .objects
                    .iter()
                    .all(|id| card.objects.iter().any(|(object, _)| object == id))
            );
            let values = card.values.expect("settings");
            assert!(
                wire::settings::HotkeyAction::ALL
                    .into_iter()
                    .all(|action| values.hotkeys.binding(action).is_some())
            );
        }
        let snapshot = fixture_selfreg_snapshot().expect("valid sidebar fixture");
        assert!(snapshot.enabled);
        assert_eq!(snapshot.pending_count, 2);
    }

    #[test]
    fn settings_data_delete_confirm_and_about_fixtures_satisfy_invariants() {
        use crate::model::{
            CoreStatusLoadState, DataInfoLoadState, DeleteRangeConfirm, SettingsEffect,
            SettingsPage,
        };

        let mut page = SettingsPage::new();
        let SettingsEffect::LoadDataInfo { generation } = page.load_data_info() else {
            panic!("load_data_info emits LoadDataInfo");
        };
        page.apply_data_info_loaded(generation, Ok(fixture_data_info_response()));
        let DataInfoLoadState::Ready(info) = page.data_info() else {
            panic!("fixture data info ready");
        };
        assert_eq!(info.backups.len(), 3);
        assert!(!info.logs_path.is_empty());

        let today = sample_day_date();
        page.set_delete_start(jiff::civil::date(2026, 11, 10), today);
        page.set_delete_end(jiff::civil::date(2026, 11, 14), today);
        page.request_delete_range(today);
        assert!(matches!(
            page.delete_confirm(),
            DeleteRangeConfirm::Pending(range) if range.days == 5
        ));

        let SettingsEffect::LoadCoreStatus { generation } = page.load_core_status() else {
            panic!("load_core_status emits LoadCoreStatus");
        };
        page.apply_core_status_loaded(generation, Ok(fixture_core_status_response()));
        let CoreStatusLoadState::Ready(status) = page.core_status() else {
            panic!("fixture core status ready");
        };
        assert!(status.recording);
        assert_eq!(status.core_version.0, env!("CARGO_PKG_VERSION"));

        let SettingsEffect::LoadBrowserHosts { generation } = page.load_browser_hosts() else {
            panic!("load_browser_hosts emits LoadBrowserHosts");
        };
        page.apply_browser_hosts_loaded(generation, Ok(fixture_browser_hosts_response()));
        let crate::model::BrowserHostsLoadState::Ready(hosts) = page.browser_hosts() else {
            panic!("fixture browser hosts ready");
        };
        let browsers: Vec<_> = hosts.iter().map(|host| host.browser).collect();
        assert_eq!(
            browsers,
            [
                wire::browser::BrowserKind::Chrome,
                wire::browser::BrowserKind::Edge,
                wire::browser::BrowserKind::Firefox
            ]
        );
    }

    #[test]
    fn today_selection_and_context_share_the_normal_fixture() {
        use crate::model::{BuiltinCategory, CategoryName, RankingKind};
        let normal = crate::sample::SampleDay::new().day;
        let interactive = sample_live_day();
        assert_eq!(normal.main_track(), interactive.main_track());
        assert_eq!(normal.hourly(), interactive.hourly());
        assert_eq!(normal.category_totals(), interactive.category_totals());
        assert_eq!(
            interactive
                .live_time_context()
                .expect("interactive context")
                .date,
            normal.date()
        );
        let overview = today_overview(&interactive).expect("overview");
        assert_eq!(
            overview.summary.active,
            std::time::Duration::from_secs(447 * 60)
        );
        assert_eq!(overview.categories.len(), 5);
        assert!(
            !overview
                .categories
                .iter()
                .any(|part| interactive.category(part.category).name
                    == CategoryName::Builtin(BuiltinCategory::Learning))
        );
        let names: Vec<_> = interactive
            .lanes()
            .iter()
            .map(|lane| interactive.app(lane.app).name.as_str())
            .collect();
        assert_eq!(
            names,
            [
                "Visual Studio Code",
                "Microsoft Edge",
                "飞书",
                "微信",
                "Windows Terminal"
            ]
        );
        assert_eq!(interactive.ranking(RankingKind::Apps).len(), 5);
        let span = TimeSpan::new(TimeOfDay::hm(10, 20), TimeOfDay::hm(11, 5));
        let parts = selection_breakdown(span).expect("design selection");
        assert_eq!(
            parts
                .iter()
                .map(|(_, duration)| duration.as_secs() / 60)
                .collect::<Vec<_>>(),
            [34, 1, 10]
        );
        let range = interactive.utc_range(span).expect("range");
        assert_eq!(interactive.span_for_utc(range), Some(span));
    }

    #[test]
    fn today_websites_preview_fixture_satisfies_invariants() {
        use crate::model::RankLabel;
        assert_eq!(sample_live_day().websites().len(), 4);
        let day = sample_live_day_with_websites(fixture_preview_websites());
        let rows = day.websites();
        assert_eq!(rows.len(), 6);
        assert!(
            rows.iter()
                .any(|row| row.label == RankLabel::Visible("xn--mnchen-3ya.de".to_owned()))
        );
        assert!(
            rows.iter()
                .any(|row| row.label == RankLabel::BrowserInternal)
        );
        assert!(rows.iter().any(|row| row.label == RankLabel::LocalFile));
    }
}
