//! Fixed presentation inputs for the preview; no pipe or background queries.
mod fixtures;
pub(super) use fixtures::*;

pub(super) use std::collections::BTreeMap;

pub(super) use gpui_kit::Context;
pub(super) use gpui_kit::Window;
pub(super) use gpui_kit::point;
pub(super) use gpui_kit::px;
pub(super) use quartz_schema as wire;
pub(super) use quartz_schema::state::LocaleSettings;
pub(super) use quartz_schema::state::StateSnapshot;
pub(super) use quartz_schema::status::StopReason;

pub(super) use crate::app::preview::PreviewState;
pub(super) use crate::app::preview::TodayPreviewState;
pub(super) use crate::app::shell::AppShell;
pub(super) use crate::app::shell::OpenDetails;
pub(super) use crate::app::shell::PanelContent;
pub(super) use crate::app::shell::live::LoadPhase;
pub(super) use crate::app::shell::pages::rules::RulesScreen;
pub(super) use crate::app::shell::pages::rules::host::RulesEvent;
pub(super) use crate::app::shell::pages::selfreg::SelfRegScreen;
pub(super) use crate::app::shell::pages::today::live_details::DetailPhase;
pub(super) use crate::app::shell::pages::today::live_details::LivePanel;
pub(super) use crate::app::shell::pages::today::live_details::PanelHeading;
pub(super) use crate::app::shell::pages::today::timeline::SegmentContextMenu;
pub(super) use crate::app::shell::pages::today::timeline::TimelineDragMode;
pub(super) use crate::app::shell::pages::week::WeekScreen;
pub(super) use crate::format::Formatter;
pub(super) use crate::format::Msg;
pub(super) use crate::model::AnnotationEditorEffect;
pub(super) use crate::model::Day;
pub(super) use crate::model::DetailsSubject;
pub(super) use crate::model::QueryProgress;
pub(super) use crate::model::RuleEditorEffect;
pub(super) use crate::model::RuleImportEffect;
pub(super) use crate::model::RulesEffect;
pub(super) use crate::model::RulesTab;
pub(super) use crate::model::SegmentId;
pub(super) use crate::model::TimeOfDay;
pub(super) use crate::model::TimeSpan;
pub(super) use crate::model::UnclassifiedEffect;
pub(super) use crate::model::WeekEffect;
pub(super) use crate::model::live_details::LiveDetails;
pub(super) use crate::model::weekday_from_protocol;
pub(super) use crate::request::DetailData;
pub(super) use crate::request::EntityData;
pub(super) use crate::request::EntityKey;
pub(super) use crate::request::LoadDataError;
pub(super) use crate::request::UtcRange;
pub(super) use crate::timeline_scale::RangeSelectGesture;

pub(in crate::app::shell) const MINUTE_MS: i64 = 60_000;
pub(in crate::app::shell) const HOUR_MS: i64 = 60 * MINUTE_MS;
/// Vertical offset from the top of the timeline plot to the first application swimlane.
pub(in crate::app::shell) const CLASSIFY_MENU_PLOT_OFFSET_Y: f32 = 40.;
/// Initial fallback position for the classify-as menu before plot bounds are measured.
pub(in crate::app::shell) const CLASSIFY_MENU_FALLBACK_X: f32 = 560.;
pub(in crate::app::shell) const CLASSIFY_MENU_FALLBACK_Y: f32 = 280.;

/// Unclassified VS Code interval in the shared Today fixture.
#[cfg(test)]
pub(in crate::app::shell) const CLASSIFY_SEGMENT_ID: SegmentId = SegmentId::new(16);

pub(in crate::app::shell) const PREVIEW_RULES_VERSION: &str = "preview-rules-v1";
pub(in crate::app::shell) const PREVIEW_USER_SET_KEY: &str = "user.study-sites";
pub(in crate::app::shell) const PREVIEW_USER_SET_VERSION: u32 = 3;
pub(in crate::app::shell) const PREVIEW_PROGRESS_DONE: u32 = 120;
pub(in crate::app::shell) const PREVIEW_PROGRESS_TOTAL: u32 = 365;
pub(in crate::app::shell) const PREVIEW_WEEK_PROGRESS_DONE: u32 = 4;
pub(in crate::app::shell) const PREVIEW_WEEK_PROGRESS_TOTAL: u32 = 6;
/// Offset from week start to today in the Week preview so the 7th day is one empty future day.
pub(in crate::app::shell) const PREVIEW_WEEK_TODAY_OFFSET: i64 = 5;

pub(in crate::app::shell) const CAT_DEV_UUID: &str = "11111111-1111-4111-8111-111111111111";
pub(in crate::app::shell) const CAT_LEARN_UUID: &str = "22222222-2222-4222-8222-222222222222";
pub(in crate::app::shell) const CAT_COMM_UUID: &str = "33333333-3333-4333-8333-333333333333";
pub(in crate::app::shell) const CAT_ENTERTAIN_UUID: &str = "44444444-4444-4444-8444-444444444444";
pub(in crate::app::shell) const CAT_SYSTEM_UUID: &str = "55555555-5555-4555-8555-555555555555";
pub(in crate::app::shell) const CAT_RESEARCH_UUID: &str = "66666666-6666-4666-8666-666666666666";
pub(in crate::app::shell) const CAT_ARCHIVED_UUID: &str = "77777777-7777-4777-8777-777777777777";
pub(in crate::app::shell) const CAT_BROWSE_UUID: &str = "99999999-9999-4999-8999-999999999999";
pub(in crate::app::shell) const CAT_NEW_UUID: &str = "88888888-8888-4888-8888-888888888888";

pub(in crate::app::shell) const ANNO_1_UUID: &str = "aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa";
pub(in crate::app::shell) const ANNO_2_UUID: &str = "bbbbbbbb-bbbb-4bbb-8bbb-bbbbbbbbbbbb";
pub(in crate::app::shell) const ANNO_3_UUID: &str = "cccccccc-cccc-4ccc-8ccc-cccccccccccc";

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
    Mcp,
    About,
}

#[derive(Debug)]
pub(super) struct PreviewDay {
    pub timeline_overlay: Option<PreviewTimelineOverlay>,
    pub last_selection: Option<RangeSelectGesture>,
    pub last_menu: Option<SegmentContextMenu>,
}

/// The web design supplies independent overview totals and timeline intervals.
#[derive(Debug)]
pub(super) struct PreviewOverview {
    pub summary: crate::model::DaySummary,
    pub categories: Vec<crate::model::CategoryTotal>,
}

pub(in crate::app::shell) fn today_overview(day: &Day) -> Option<PreviewOverview> {
    use crate::model::BuiltinCategory;
    pub(super) use crate::model::CategoryName;
    pub(super) use crate::model::CategoryTotal;
    pub(super) use crate::model::DaySummary;
    pub(super) use crate::model::Share;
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
    use crate::model::BuiltinCategory;
    pub(super) use crate::model::CategoryName;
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
    use crate::model::BuiltinCategory;
    pub(super) use crate::model::CategoryName;
    pub(super) use crate::model::CategoryTotal;
    pub(super) use crate::model::RankKey;
    pub(super) use crate::model::RankLabel;
    pub(super) use crate::model::RankingKind;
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
        if matches!(state, PreviewState::Ruling(_)) {
            self.categories.update(cx, |store, cx| {
                store.load_preview(fixture_categories_response(), cx)
            });
        }
        self.preview.gallery = match state {
            PreviewState::Components => Some(Gallery::Components),
            PreviewState::Templates => Some(Gallery::Templates),
            _ => None,
        };
        self.preview.scroll = crate::app::preview::initial_scroll_handle(scroll_y);
        self.rules_page().update(cx, |page, cx| {
            page.prepare_preview(state, self.preview.scroll.clone(), cx)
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
        ) || self.formatter(cx).language()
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
            self.today_page().read(cx).selected_date()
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
            self.today_page()
                .update(cx, |page, cx| page.preview_empty_day(selected, cx));
        }
        if scenario == Some(TodayPreviewState::DatePicker) {
            self.today_page()
                .update(cx, |page, cx| page.preview_calendar(selected, cx));
        }

        self.rules_page().update(cx, |page, cx| {
            page.apply_preview_scenario(state, selected, window, cx)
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
                self.today_page()
                    .update(cx, |page, cx| page.preview_websites(cx));
            }
            PreviewState::TodayAnnotations => {
                self.set_side_panel(
                    Some(crate::app::shell::side_panel::SidePanel::Annotation),
                    cx,
                );
                self.today_page()
                    .update(cx, |page, cx| page.preview_annotations(cx));
            }
            PreviewState::AnnotationEditor => {
                self.set_side_panel(
                    Some(crate::app::shell::side_panel::SidePanel::Annotation),
                    cx,
                );
                self.today_page()
                    .update(cx, |page, cx| page.preview_annotation_editor(cx));
            }
            PreviewState::TimelineSelect => {
                self.today_page()
                    .update(cx, |page, cx| page.preview_timeline_selection(cx));
                timeline_overlay = Some(PreviewTimelineOverlay::DragSelect(TimeSpan::new(
                    TimeOfDay::hm(10, 20),
                    TimeOfDay::hm(11, 5),
                )));
            }
            PreviewState::ClassifyMenu => {
                self.set_side_panel(None, cx);
                timeline_overlay = Some(
                    self.today_page()
                        .update(cx, |page, cx| page.configure_classify_menu_preview(cx)),
                );
            }
            PreviewState::Week => {
                self.rules_page()
                    .update(cx, |page, cx| page.load_fixture_rules_and_categories(cx));
                self.week_screen.update(cx, |page, cx| {
                    page.preview_ready_week(today, first_weekday, cx)
                });
            }
            PreviewState::WeekLoading => {
                self.week_screen.update(cx, |page, cx| {
                    page.preview_loading_week(today, first_weekday, cx)
                });
            }
            PreviewState::WeekEmpty | PreviewState::WeekError => {
                self.week_screen.update(cx, |page, cx| {
                    page.preview_unavailable_week(state, today, first_weekday, cx)
                });
            }
            PreviewState::SettingsSaving | PreviewState::SettingsItemFailed => {
                self.settings_screen.update(cx, |page, cx| {
                    page.preview_setting_save(state, first_day_of_week, cx)
                });
            }
            PreviewState::SettingsShortenConfirm => {
                self.settings_screen.update(cx, |page, cx| {
                    page.preview_title_retention(first_day_of_week, &mut settings_section, cx)
                });
            }
            PreviewState::SettingsSelfreg
            | PreviewState::SettingsHotkeyRecording
            | PreviewState::SettingsHotkeyFailed
            | PreviewState::SettingsAddSource
            | PreviewState::SettingsSourceSecret => {
                self.settings_screen.update(cx, |page, cx| {
                    page.preview_selfreg_settings(
                        state,
                        first_day_of_week,
                        window,
                        &mut settings_section,
                        cx,
                    )
                });
            }
            PreviewState::SettingsLoadFailed => {
                self.settings_screen
                    .update(cx, |page, cx| page.preview_load_failure(cx));
            }
            PreviewState::Settings => {
                self.settings_screen
                    .update(cx, |page, cx| page.preview_general(first_day_of_week, cx));
            }
            PreviewState::SettingsResidentOff => {
                self.settings_screen.update(cx, |page, cx| {
                    page.preview_resident_off(first_day_of_week, cx)
                });
            }
            PreviewState::SettingsData => {
                self.settings_screen.update(cx, |page, cx| {
                    page.preview_data_range(today, first_day_of_week, &mut settings_section, cx)
                });
            }
            PreviewState::SettingsDeleteConfirm => {
                self.settings_screen.update(cx, |page, cx| {
                    page.preview_delete_confirmation(
                        today,
                        first_day_of_week,
                        &mut settings_section,
                        cx,
                    )
                });
            }
            PreviewState::SettingsBrowser => {
                self.settings_screen.update(cx, |page, cx| {
                    page.preview_browser(first_day_of_week, &mut settings_section, cx)
                });
            }
            PreviewState::SettingsMcp
            | PreviewState::SettingsMcpPrivacyConfirm
            | PreviewState::SettingsMcpWriteConfirm
            | PreviewState::SettingsMcpMissing => {
                self.settings_screen.update(cx, |page, cx| {
                    page.preview_mcp(state, first_day_of_week, &mut settings_section, cx)
                });
            }
            PreviewState::SettingsAbout => {
                self.settings_screen.update(cx, |page, cx| {
                    page.preview_about(first_day_of_week, &mut settings_section, cx)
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
            page.prepare_preview(state, window, self.preview.scroll.clone(), cx)
        });

        self.settings_screen.update(cx, |page, cx| {
            page.prepare_preview(
                state,
                &mut settings_section,
                self.preview.scroll.clone(),
                cx,
            )
        });
        self.week_screen.update(cx, |page, cx| {
            page.prepare_preview(self.preview.scroll.clone(), cx)
        });
        let snapshot = StateSnapshot {
            ui_resident: wire::settings::ResidentEnabled::Disabled,
            logical_date: today,
            timed_policies: Default::default(),
            foreground: None,
            recording: stop_reason.is_none(),
            stop_reason,
            browser_streams: Vec::new(),
            ui_language: if self.formatter(cx).language()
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
        };
        self.update_snapshot(snapshot.clone(), cx);
        self.today_page().update(cx, |page, cx| {
            page.prepare_preview(
                crate::app::shell::pages::today::preview::TodayPreviewData {
                    snapshot,
                    scenario,
                    timeline_overlay,
                    preview_scroll: self.preview.scroll.clone(),
                },
                cx,
            )
        });
    }

    fn configure_selfreg_preview(&mut self, cx: &mut Context<Self>) {
        if let Some(settings) = fixture_selfreg_settings(self.formatter(cx)) {
            self.set_selfreg_enabled(Some(settings.enabled()), cx);
            self.settings_screen
                .update(cx, |page, cx| page.preview_selfreg_catalog(settings, cx));
        }
        self.refresh_shell_context(cx);
        self.selfreg_page()
            .update(cx, |page, cx| page.preview_snapshot(cx));
    }
}

#[cfg(test)]
mod tests;

impl AppShell {
    pub(crate) fn show_tooltip(
        &mut self,
        segment: crate::model::SegmentId,
        position: gpui_kit::Point<gpui_kit::Pixels>,
        cx: &mut Context<Self>,
    ) {
        self.today_page()
            .update(cx, |page, cx| page.preview_tooltip(segment, position, cx));
    }
}

#[derive(Debug, Default)]
pub(super) struct ShellPreview {
    gallery: Option<Gallery>,
    scroll: Option<gpui_kit::ScrollHandle>,
}
#[derive(Debug, Clone, Copy)]
enum Gallery {
    Components,
    Templates,
}
impl AppShell {
    pub(super) fn render_gallery(
        &self,
        ui: &crate::app::widgets::Widgets<'_>,
        font_family: gpui_kit::SharedString,
        window: &mut Window,
    ) -> Option<gpui_kit::Div> {
        use gpui_kit::{
            ParentElement as _, StatefulInteractiveElement as _, Styled as _, div,
            prelude::FluentBuilder as _, px,
        };
        let gallery = self.preview.gallery?;
        let title = match gallery {
            Gallery::Components => "Quartz · 组件库",
            Gallery::Templates => "Quartz · 页面模板",
        };
        let gallery = match gallery {
            Gallery::Components => ui.component_gallery(),
            Gallery::Templates => ui.templates_gallery(),
        };
        Some(
            div()
                .flex()
                .flex_col()
                .size_full()
                .font_family(font_family)
                .child(ui.title_bar(title.into(), window))
                .child(div().flex_1().min_h(px(0.)).child(
                    gallery.when_some(self.preview.scroll.as_ref(), |gallery, scroll| {
                        gallery.track_scroll(scroll)
                    }),
                )),
        )
    }
}
