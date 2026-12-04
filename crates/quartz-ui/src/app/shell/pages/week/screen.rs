//! Week page entity, including query state, focus and local rendering.

#[cfg(feature = "preview")]
use std::time::Duration;

use gpui_kit::{
    Context, FocusHandle, InteractiveElement as _, IntoElement, ParentElement as _, Render,
    ScrollHandle, Styled as _, Window, div,
};
use quartz_protocol::topic::LocalDate;

use crate::{
    app::{tokens::Tokens, widgets::Widgets},
    format::{Arg, Formatter, Msg},
    link::Link,
    model::{CategoryCatalog, PageVisibility, WeekEffect, WeekLoadState, WeekPage},
    text_scale::TextScale,
};

/// Shared values supplied by the shell when they change.
#[derive(Debug)]
pub(in crate::app::shell) struct WeekContext {
    pub(in crate::app::shell) formatter: Formatter,
    pub(in crate::app::shell) tokens: std::rc::Rc<Tokens>,
    pub(in crate::app::shell) text_scale: TextScale,
    pub(in crate::app::shell) today: LocalDate,
    pub(in crate::app::shell) first_weekday: Option<jiff::civil::Weekday>,
    pub(in crate::app::shell) mode: gpui_kit::component::ThemeMode,
}

/// Week page state and its independently rendered GPUI view.
#[derive(Debug)]
pub(crate) struct WeekScreen<Focus = FocusHandle> {
    pub(super) week: WeekPage,
    pub(super) formatter: Formatter,
    tokens: std::rc::Rc<Tokens>,
    pub(super) text_scale: TextScale,
    pub(super) today: LocalDate,
    pub(super) first_weekday: Option<jiff::civil::Weekday>,
    mode: gpui_kit::component::ThemeMode,
    active: bool,
    pub(super) categories: Option<CategoryCatalog>,
    pub(super) link: Option<Link>,
    focus: Focus,
    pub(super) preview_scroll: Option<ScrollHandle>,
    #[cfg(feature = "preview")]
    pub(super) preview: bool,
}

impl WeekScreen {
    pub(in crate::app::shell) fn sync_context(
        &mut self,
        frame: &crate::app::shell::page_lifecycle::PageFrame,
        cx: &mut gpui_kit::Context<Self>,
    ) {
        self.sync_data_context(
            WeekContext {
                formatter: frame.formatter,
                tokens: frame.tokens.clone(),
                text_scale: frame.text_scale,
                today: frame.today,
                first_weekday: frame.first_weekday,
                mode: frame.mode,
            },
            frame.page == crate::app::shell::Page::Week,
            frame.link.clone(),
            cx,
        );
        self.sync_categories(frame.categories.as_ref(), cx);
    }

    pub(in crate::app::shell) fn sync_data_context(
        &mut self,
        context: WeekContext,
        active: bool,
        link: Option<Link>,
        cx: &mut Context<Self>,
    ) {
        let WeekContext {
            formatter,
            tokens,
            text_scale: scale,
            today,
            first_weekday,
            mode,
        } = context;

        let changed = !std::rc::Rc::ptr_eq(&self.tokens, &tokens)
            || self.mode != mode
            || self.active != active
            || self.formatter != formatter
            || self.text_scale != scale
            || self.today != today
            || self.first_weekday != first_weekday;
        self.tokens = tokens;
        self.mode = mode;
        self.active = active;
        self.formatter = formatter;
        self.text_scale = scale;
        self.today = today;
        self.first_weekday = first_weekday;
        self.link = link;
        if changed {
            cx.notify();
        }
    }

    pub(in crate::app::shell) fn sync_categories(
        &mut self,
        categories: Option<&CategoryCatalog>,
        cx: &mut Context<Self>,
    ) {
        if self.categories.as_ref() != categories {
            self.categories = categories.cloned();
            cx.notify();
        }
    }

    pub(in crate::app::shell) fn can_leave(
        &self,
        _: crate::app::shell::Page,
        _: &mut Context<Self>,
    ) -> crate::app::shell::page_lifecycle::LeaveOutcome {
        crate::app::shell::page_lifecycle::LeaveOutcome::Allow
    }

    pub(in crate::app::shell) fn deactivate(&mut self, _: &mut Context<Self>) {}

    pub(in crate::app::shell) fn dismiss_transient(
        &mut self,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> bool {
        false
    }

    pub(in crate::app::shell) fn handle_priority_key(
        &mut self,
        _: &gpui_kit::KeyDownEvent,
        _: &mut gpui_kit::Context<Self>,
    ) -> bool {
        false
    }

    pub(in crate::app::shell) fn handle_page_key(
        &mut self,
        _: &gpui_kit::KeyDownEvent,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> bool {
        false
    }

    pub(in crate::app::shell) fn new(context: WeekContext, cx: &mut Context<Self>) -> Self {
        Self::with_focus(context, cx.focus_handle())
    }
}

impl<Focus> WeekScreen<Focus> {
    fn with_focus(context: WeekContext, focus: Focus) -> Self {
        let WeekContext {
            formatter,
            tokens,
            text_scale,
            today,
            first_weekday,
            mode,
        } = context;
        Self {
            week: WeekPage::new(),
            formatter,
            tokens,
            text_scale,
            today,
            first_weekday,
            mode,
            active: false,
            categories: None,
            link: None,
            focus,
            preview_scroll: None,
            #[cfg(feature = "preview")]
            preview: false,
        }
    }

    pub(in crate::app::shell) fn open_week_state(&mut self) -> WeekEffect {
        let Some(first_weekday) = self.first_weekday else {
            return WeekEffect::None;
        };
        self.week.open(self.today, first_weekday)
    }

    pub(in crate::app::shell) fn visibility(&self) -> PageVisibility {
        if self.active {
            PageVisibility::Visible
        } else {
            PageVisibility::Hidden
        }
    }

    pub(in crate::app::shell) fn snapshot_changed_state(
        &mut self,
        previous_today: LocalDate,
    ) -> WeekEffect {
        self.week.on_snapshot_changed(
            previous_today,
            self.today,
            self.first_weekday,
            self.visibility(),
        )
    }

    pub(in crate::app::shell) fn subtitle(&self) -> Option<String> {
        let formatter = &self.formatter;
        let range = self
            .week
            .week_start()
            .zip(self.week.week_end_inclusive())
            .map(|(start, end)| formatter.week_range(start, end));
        range.map(|range| {
            let status = match self.week.state() {
                WeekLoadState::Loading => formatter.text(Msg::WeekCalculating),
                WeekLoadState::Ready(data) if data.is_empty() => formatter.text(Msg::WeekNoRecords),
                WeekLoadState::Ready(data) => formatter.text_with(
                    Msg::WeekTotal,
                    &[Arg::Duration.with(&formatter.duration(data.total_active))],
                ),
                WeekLoadState::Failed(_) => {
                    #[cfg(feature = "preview")]
                    if self.preview {
                        return format!(
                            "{range} · {}",
                            formatter.text_with(
                                Msg::WeekTotal,
                                &[Arg::Duration.with(
                                    &formatter.duration(Duration::from_secs((32 * 60 + 3) * 60))
                                )]
                            )
                        );
                    }
                    String::new()
                }
            };
            if status.is_empty() {
                range
            } else {
                format!("{range} · {status}")
            }
        })
    }
}

impl Render for WeekScreen {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let tokens = self.tokens.clone();
        let ui = Widgets::new(&tokens, self.mode, self.text_scale);
        div()
            .flex()
            .flex_col()
            .size_full()
            .track_focus(&self.focus)
            .child(self.render_week(&ui, cx))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        app::runtime::ThemeBundle,
        link::{LoadDataError, RequestCoreError},
        model::{ProgressUpdate, QueryProgress},
    };
    use jiff::civil::{Weekday, date};

    fn page() -> WeekScreen<()> {
        WeekScreen::with_focus(
            WeekContext {
                formatter: Formatter::new(quartz_i18n::Language::English),
                tokens: ThemeBundle::embedded().expect("embedded theme").tokens(),
                text_scale: TextScale::UNSCALED,
                today: date(2026, 11, 21),
                first_weekday: Some(Weekday::Monday),
                mode: gpui_kit::component::ThemeMode::Light,
            },
            (),
        )
    }

    #[test]
    fn opening_uses_page_date_and_requires_a_locale() {
        let mut page = page();
        page.first_weekday = None;
        assert_eq!(page.open_week_state(), WeekEffect::None);
        assert!(page.week.week_start().is_none());
        page.first_weekday = Some(Weekday::Sunday);
        let WeekEffect::Query {
            week_start, today, ..
        } = page.open_week_state()
        else {
            panic!("opening a week with a locale requests its data");
        };
        assert_eq!(week_start, date(2026, 11, 15));
        assert_eq!(today, page.today);
    }

    #[test]
    fn hidden_page_realigns_on_rollover_without_loading_until_opened() {
        let mut page = page();
        assert_eq!(page.visibility(), PageVisibility::Hidden);
        let _ = page.open_week_state();
        let previous_today = page.today;
        page.today = date(2026, 11, 23);
        assert_eq!(
            page.snapshot_changed_state(previous_today),
            WeekEffect::None
        );
        assert_eq!(page.week.week_start(), Some(date(2026, 11, 23)));
        page.active = true;
        assert_eq!(page.visibility(), PageVisibility::Visible);
        assert!(matches!(page.open_week_state(), WeekEffect::Query { .. }));
    }

    #[test]
    fn losing_locale_clears_page_range_and_rejects_in_flight_progress_and_results() {
        let mut page = page();
        let WeekEffect::Query {
            generation,
            week_start,
            today,
            ..
        } = page.open_week_state()
        else {
            panic!("opening week requests data");
        };
        let progress = QueryProgress { done: 1, total: 6 };
        assert_eq!(
            page.week.apply_progress(generation, progress),
            ProgressUpdate::Applied
        );
        page.first_weekday = None;
        assert_eq!(page.snapshot_changed_state(today), WeekEffect::None);
        assert!(page.week.week_start().is_none());
        assert!(page.subtitle().is_none());
        assert_eq!(
            page.week.apply_progress(generation, progress),
            ProgressUpdate::Ignored
        );
        assert_eq!(
            page.week.apply_loaded(
                generation,
                week_start,
                today,
                Err(LoadDataError::from(RequestCoreError::Disconnected)),
                None,
            ),
            WeekEffect::None
        );
        assert!(matches!(page.week.state(), WeekLoadState::Loading));
    }

    #[test]
    fn failed_page_subtitle_retains_its_selected_week_range() {
        let mut page = page();
        let WeekEffect::Query {
            generation,
            week_start,
            today,
            ..
        } = page.open_week_state()
        else {
            panic!("opening week requests data");
        };
        assert_eq!(
            page.week.apply_loaded(
                generation,
                week_start,
                today,
                Err(LoadDataError::from(RequestCoreError::Disconnected)),
                None,
            ),
            WeekEffect::None
        );
        let range = page.formatter.week_range(week_start, date(2026, 11, 22));
        assert_eq!(page.subtitle(), Some(range));
        #[cfg(feature = "preview")]
        {
            page.preview = true;
            assert!(
                page.subtitle().expect("preview subtitle").contains(
                    &page
                        .formatter
                        .duration(Duration::from_secs((32 * 60 + 3) * 60))
                )
            );
        }
    }

    #[cfg(feature = "preview")]
    #[test]
    fn page_preview_hooks_cover_ready_loading_empty_and_failed_states() {
        let mut ready = page();
        ready.configure_week_preview(ready.today, Weekday::Monday);
        let WeekLoadState::Ready(data) = ready.week.state() else {
            panic!("week preview loads its fixture");
        };
        assert_eq!(data.total_active, Duration::from_secs((32 * 60 + 3) * 60));
        assert_eq!(data.days.len(), crate::model::WEEK_DAY_COUNT);
        assert!(data.days.first().expect("Monday").focus_share.is_some());
        assert_eq!(
            data.days.last().expect("Sunday").kind,
            crate::model::WeekDayKind::Future
        );

        let mut loading = page();
        loading.configure_week_loading_preview(loading.today, Weekday::Monday);
        assert!(matches!(loading.week.state(), WeekLoadState::Loading));
        assert_eq!(
            loading.week.progress().current(),
            Some(QueryProgress { done: 4, total: 6 })
        );

        let mut empty = page();
        empty.configure_week_unavailable_preview(empty.today, Weekday::Monday, true);
        assert!(matches!(empty.week.state(), WeekLoadState::Ready(data) if data.is_empty()));
        assert!(!empty.week.is_current_week(empty.today));

        let mut failed = page();
        failed.configure_week_unavailable_preview(failed.today, Weekday::Monday, false);
        assert!(matches!(failed.week.state(), WeekLoadState::Failed(error)
            if error.code().to_string() == "timeout"));
    }
}
