//! Week page entity, including query state, focus and local rendering.

use crate::app::shell::coordination::{ShellSignal, ShellSignalOutcome};

#[cfg(feature = "preview")]
use gpui_kit::ScrollHandle;

use gpui_kit::{
    Context, FocusHandle, InteractiveElement as _, IntoElement, ParentElement as _, Render,
    Styled as _, Window, div,
};
use quartz_schema::topic::LocalDate;

use crate::{
    app::widgets::Widgets,
    model::{PageVisibility, WeekEffect, WeekPage},
};

/// Week page state and its independently rendered GPUI view.
#[derive(Debug)]
pub(crate) struct WeekScreen {
    pub(in crate::app::shell) context: crate::app::shell::shell_context::PageContext,
    pub(super) week: WeekPage,

    pub(super) categories: gpui_kit::Entity<crate::app::shell::pages::categories::CategoryStore>,

    focus: FocusHandle,
    #[cfg(feature = "preview")]
    pub(super) preview_scroll: Option<ScrollHandle>,
}

impl WeekScreen {
    pub(in crate::app::shell) fn on_shell_signal(
        &mut self,
        signal: &ShellSignal<'_>,
        cx: &mut Context<Self>,
    ) -> ShellSignalOutcome {
        match signal {
            ShellSignal::DayChanged(date) => self.on_day_changed(*date, cx),
            ShellSignal::StateChanged { previous_today, .. } => {
                self.on_snapshot_changed(*previous_today, cx)
            }
            ShellSignal::RulesMutated => self.on_rules_mutated(cx),
            ShellSignal::Shown => self.activate(cx),
            _ => {}
        }
        ShellSignalOutcome::None
    }
}

impl WeekScreen {
    pub(in crate::app::shell) fn panel_focus(&self, _: &gpui_kit::App) -> FocusHandle {
        self.focus.clone()
    }
    pub(in crate::app::shell) fn can_leave(
        &self,
        _: crate::app::shell::Page,
        _: crate::app::shell::page_lifecycle::LeaveDecision,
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

    pub(in crate::app::shell) fn new(
        context: crate::app::shell::shell_context::PageContext,
        categories: gpui_kit::Entity<crate::app::shell::pages::categories::CategoryStore>,
        cx: &mut Context<Self>,
    ) -> Self {
        context.observe(crate::app::shell::Page::Week, cx);

        cx.observe(&categories, |_, _, cx| cx.notify()).detach();

        Self {
            context,
            week: WeekPage::new(),

            categories,

            focus: cx.focus_handle(),
            #[cfg(feature = "preview")]
            preview_scroll: None,
        }
    }
}

impl WeekScreen {
    pub(in crate::app::shell) fn open_week_state(&mut self, cx: &gpui_kit::App) -> WeekEffect {
        let shell_today = self.context.env.read(cx).today;
        let shell_first_weekday = self.context.env.read(cx).first_weekday;

        super::logic::open(&mut self.week, shell_today, shell_first_weekday)
    }

    pub(in crate::app::shell) fn visibility(&self, cx: &gpui_kit::App) -> PageVisibility {
        let shell_page = self.context.nav.read(cx).page;

        if shell_page == crate::app::shell::Page::Week {
            PageVisibility::Visible
        } else {
            PageVisibility::Hidden
        }
    }

    pub(in crate::app::shell) fn snapshot_changed_state(
        &mut self,
        previous_today: LocalDate,
        cx: &gpui_kit::App,
    ) -> WeekEffect {
        let shell_today = self.context.env.read(cx).today;
        let shell_first_weekday = self.context.env.read(cx).first_weekday;

        self.week.on_snapshot_changed(
            previous_today,
            shell_today,
            shell_first_weekday,
            self.visibility(cx),
        )
    }

    pub(in crate::app::shell) fn subtitle(&self, cx: &gpui_kit::App) -> Option<String> {
        super::logic::subtitle(&self.week, &self.context.env.read(cx).formatter)
    }
}

impl Render for WeekScreen {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let shell_tokens = self.context.env.read(cx).tokens.clone();
        let shell_mode = self.context.env.read(cx).mode;
        let shell_text_scale = self.context.env.read(cx).text_scale;

        let tokens = shell_tokens;
        let ui = Widgets::new(&tokens, shell_mode, shell_text_scale);
        div()
            .flex()
            .flex_col()
            .size_full()
            .track_focus(&self.focus)
            .child(self.render_week(&ui, cx))
    }
}
