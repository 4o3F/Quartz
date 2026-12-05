//! Recovery actions and the main shell's window content.

use super::state::LaunchState;
use crate::{
    app::{
        AppShell, Page, RangeChoice, ShellInit, Widgets,
        failure_screen::{FailureScreen, RecoveryActivity},
    },
    failure::{Failure, FailureAction, FailureKind},
    format::Msg,
    link::ConnectionState,
    model::Day,
    text_scale::{LiveTextScale, TextScaleChange},
};
use gpui_kit::{
    AppContext as _, Context, Div, Entity, InteractiveElement as _, IntoElement,
    ParentElement as _, Render, StatefulInteractiveElement as _, Styled as _, Window,
    component::ActiveTheme as _, div, px,
};
use quartz_i18n::LanguageExt as _;
use quartz_schema::state::StateSnapshot;
use std::{cell::RefCell, rc::Rc};

#[derive(Debug, Clone, Copy)]
enum LinkAction {
    Retry,
    StartCore,
}

/// The recovery card can retain its failure while the transport reconnects.
#[derive(Debug)]
struct RecoveryState {
    connection: ConnectionState,
    activity: RecoveryActivity,
}
impl RecoveryState {
    fn new(connection: ConnectionState) -> Self {
        Self {
            connection,
            activity: RecoveryActivity::Idle,
        }
    }
    fn set_connection(&mut self, connection: ConnectionState) {
        self.connection = connection;
        self.activity = RecoveryActivity::Idle;
    }
    fn observe_connection(&mut self, connection: ConnectionState) -> bool {
        if matches!(connection, ConnectionState::Connecting)
            && self.activity == RecoveryActivity::StartingCore
        {
            return false;
        }
        self.set_connection(connection);
        true
    }
}

#[derive(Debug)]
pub(super) struct LaunchWindow {
    state: Rc<RefCell<LaunchState>>,
    recovery: RecoveryState,
    text_scale: LiveTextScale,
    shell: Option<Entity<AppShell>>,
    screen: Entity<FailureScreen>,
    query_generations: crate::app::QueryGenerations,
    pending_review: Option<quartz_schema::selfreg::SelfregOpenReview>,
}
impl Render for LaunchWindow {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let tokens = crate::app::system_theme::SystemTheme::tokens(cx);
        let ui = Widgets::new(&tokens, cx.theme().mode, self.text_scale.current());
        let formatter = self.state.borrow().formatter();
        self.screen.update(cx, |screen, cx| {
            screen.set_format(formatter, self.text_scale.current(), cx)
        });
        let content = match &self.recovery.connection {
            ConnectionState::Failed(_) | ConnectionState::Connecting => div()
                .flex_1()
                .min_h(px(0.))
                .child(self.screen.clone())
                .into_any_element(),
            ConnectionState::Connected { .. } => {
                if let Some(shell) = &self.shell {
                    return div().size_full().child(shell.clone()).into_any_element();
                }
                self.content(&ui)
                    .child(formatter.text(Msg::LinkConnecting))
                    .into_any_element()
            }
        };
        div()
            .flex()
            .flex_col()
            .size_full()
            .bg(ui.palette.window_background)
            .text_color(ui.palette.text_primary)
            .child(ui.title_bar(formatter.text(Msg::AppName), window))
            .child(content)
            .into_any_element()
    }
}
impl LaunchWindow {
    pub(super) fn new(
        state: Rc<RefCell<LaunchState>>,
        text_scale: LiveTextScale,
        query_generations: crate::app::QueryGenerations,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let shared = state.borrow();
        let failure = match shared.connection() {
            ConnectionState::Failed(failure) => Some(failure.clone()),
            ConnectionState::Connecting | ConnectionState::Connected { .. } => None,
        };
        let recovery = RecoveryState::new(shared.connection().clone());
        let screen =
            cx.new(|_| FailureScreen::new(failure, shared.formatter(), text_scale.current()));
        drop(shared);
        cx.subscribe_in(&screen, window, |this, _, action, window, cx| {
            this.act(*action, window, cx)
        })
        .detach();
        Self {
            state,
            recovery,
            text_scale,
            shell: None,
            screen,
            query_generations,
            pending_review: None,
        }
    }
    pub(super) fn initialize(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.acknowledge_frame(window, cx);
        let snapshot = self.state.borrow().snapshot().cloned();
        if let Some(snapshot) = snapshot {
            self.apply_snapshot(snapshot, window, cx);
            cx.notify();
        }
    }
    pub(super) fn refresh_text_scale(&mut self, cx: &mut Context<Self>) {
        if self.text_scale.refresh() == TextScaleChange::Changed {
            cx.notify();
        }
    }

    fn content(&self, ui: &Widgets<'_>) -> gpui_kit::Stateful<Div> {
        div()
            .id("launch-content")
            .flex()
            .flex_col()
            .flex_1()
            .min_h(px(0.))
            .overflow_y_scroll()
            .gap(ui.metrics.space.l)
            .p(ui.metrics.space.xxxl)
            .w_full()
    }
    fn act(&mut self, action: FailureAction, window: &mut Window, cx: &mut Context<Self>) {
        match action {
            FailureAction::CopyDetails => {} // The screen owns clipboard operations.
            FailureAction::Exit => Self::quit(cx),
            FailureAction::RetryConnection => self.run_action(LinkAction::Retry, window, cx),
            FailureAction::StartCore | FailureAction::RetryStartCore => {
                self.run_action(LinkAction::StartCore, window, cx)
            }
        }
    }
    fn run_action(&mut self, action: LinkAction, window: &mut Window, cx: &mut Context<Self>) {
        let link = self.state.borrow().link();
        let Some(link) = link else {
            self.set_connection(
                ConnectionState::Failed(Failure::new(FailureKind::InterfaceUnavailable)),
                cx,
            );
            cx.notify();
            return;
        };
        match action {
            LinkAction::Retry => {
                self.recovery.connection = ConnectionState::Connecting;
                self.screen
                    .update(cx, |screen, cx| screen.set_failure(None, cx));
            }
            LinkAction::StartCore => {
                self.recovery.activity = RecoveryActivity::StartingCore;
                self.screen.update(cx, |screen, cx| {
                    screen.set_activity(RecoveryActivity::StartingCore, cx)
                });
            }
        }
        cx.notify();
        cx.spawn_in(window, async move |this, cx| {
            let result = match action {
                LinkAction::Retry => link
                    .retry()
                    .await
                    .map_err(|error| Failure::from_request(&error)),
                LinkAction::StartCore => link
                    .start_core()
                    .await
                    .map_err(|error| Failure::from_start(&error)),
            };
            if let Err(failure) = result
                && this
                    .update_in(cx, |this, _, cx| {
                        this.set_connection(ConnectionState::Failed(failure), cx);
                        cx.notify();
                    })
                    .is_err()
            {
                tracing::debug!("UI closed during failure action");
            }
        })
        .detach();
    }
    fn acknowledge_frame(&self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(link) = self.state.borrow().link() else {
            return;
        };
        cx.on_next_frame(window, move |_, _, cx| {
            cx.spawn(async move |_, _| {
                if let Err(error) = link.first_frame().await {
                    tracing::warn!(%error, "could not queue UI first frame");
                }
            })
            .detach();
        });
    }
    pub(super) fn quit(cx: &mut Context<Self>) {
        cx.defer(|cx| {
            for handle in cx.windows() {
                if let Err(error) = handle.update(cx, |_, window, _| window.remove_window()) {
                    tracing::warn!(%error, "could not close UI window");
                }
            }
            cx.quit();
        });
    }
    fn set_connection(&mut self, state: ConnectionState, cx: &mut Context<Self>) {
        self.recovery.set_connection(state);
        self.refresh_connection(cx);
    }
    pub(super) fn connection_changed(&mut self, state: ConnectionState, cx: &mut Context<Self>) {
        if self.recovery.observe_connection(state) {
            self.refresh_connection(cx);
        }
    }
    fn refresh_connection(&mut self, cx: &mut Context<Self>) {
        let failure = match &self.recovery.connection {
            ConnectionState::Failed(failure) => Some(failure.clone()),
            ConnectionState::Connecting | ConnectionState::Connected { .. } => None,
        };
        self.screen
            .update(cx, |screen, cx| screen.set_failure(failure, cx));
    }
    pub(super) fn apply_snapshot(
        &mut self,
        snapshot: StateSnapshot,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let formatter = self.state.borrow().formatter();
        let language = formatter.language();
        language.set_global();
        gpui_kit::component::set_locale(language.code());
        if let Some(shell) = &self.shell {
            shell.update(cx, |shell, cx| shell.state_changed(snapshot, formatter, cx));
        } else if let Some(link) = self.state.borrow().link() {
            let init = ShellInit {
                day: Day::empty(snapshot.logical_date),
                formatter,
                tokens: Rc::new(
                    crate::app::system_theme::SystemTheme::tokens(cx)
                        .as_ref()
                        .clone(),
                ),
                page: Page::Today,
                details: None,
                range: RangeChoice::FullDay,
                text_scale: self.text_scale,
            };
            let shell = cx.new(|cx| {
                let mut shell = AppShell::new(init, window, cx);
                shell.connect(link, snapshot, cx);
                shell.resume_queries(self.query_generations, cx);
                shell
            });
            self.shell = Some(shell);
            if let Some(intent) = self.pending_review.take()
                && let Some(shell) = &self.shell
            {
                shell.update(cx, |shell, cx| {
                    shell.open_selfreg_review(intent, window, cx)
                });
            }
        }
    }
    pub(super) fn prepare_hide(&mut self, cx: &mut Context<Self>) {
        if let Some(shell) = &self.shell {
            shell.update(cx, |shell, cx| shell.prepare_hide(cx));
        }
    }
    pub(super) fn reopen(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let connection = self.state.borrow().connection().clone();
        self.set_connection(connection, cx);
        let had_shell = self.shell.is_some();
        let snapshot = self.state.borrow().snapshot().cloned();
        if let Some(snapshot) = snapshot {
            self.apply_snapshot(snapshot, window, cx);
        } else {
            let language = self.state.borrow().formatter().language();
            language.set_global();
            gpui_kit::component::set_locale(language.code());
        }
        if had_shell && let Some(shell) = &self.shell {
            shell.update(cx, |shell, cx| shell.on_shown(cx));
        }
        self.acknowledge_frame(window, cx);
        cx.notify();
    }
    pub(super) fn open_review(
        &mut self,
        intent: quartz_schema::selfreg::SelfregOpenReview,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(shell) = &self.shell {
            shell.update(cx, |shell, cx| {
                shell.open_selfreg_review(intent, window, cx)
            });
        } else {
            self.pending_review = Some(intent);
        }
        self.activate(window, cx);
    }
    pub(super) fn with_shell(
        &self,
        cx: &mut Context<Self>,
        f: impl FnOnce(&mut AppShell, &mut Context<AppShell>),
    ) {
        if let Some(shell) = &self.shell {
            shell.update(cx, f);
        }
        cx.notify();
    }
    pub(super) fn query_generations(
        &self,
        cx: &gpui_kit::App,
    ) -> Option<crate::app::QueryGenerations> {
        self.shell
            .as_ref()
            .map(|shell| shell.read(cx).query_generations(cx))
    }
    pub(super) fn activate(&self, window: &mut Window, cx: &mut Context<Self>) {
        // GPUI restores minimized Windows windows before requesting foreground activation.
        window.activate_window();
        cx.activate(true);
        self.acknowledge_frame(window, cx);
        cx.notify();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use quartz_schema::{CoreVersion, InstanceId};

    #[test]
    fn starting_core_keeps_failure_details_until_the_connection_finishes() {
        let mut state = RecoveryState::new(ConnectionState::Failed(Failure::new(
            FailureKind::CoreNotRunning,
        )));
        state.activity = RecoveryActivity::StartingCore;
        assert!(!state.observe_connection(ConnectionState::Connecting));
        assert!(matches!(state.connection, ConnectionState::Failed(_)));
        assert_eq!(state.activity, RecoveryActivity::StartingCore);
        assert!(state.observe_connection(ConnectionState::Connected {
            instance_id: InstanceId("launch-test".into()),
            core_version: CoreVersion("test".into()),
        }));
        assert!(matches!(
            state.connection,
            ConnectionState::Connected { .. }
        ));
        assert_eq!(state.activity, RecoveryActivity::Idle);
    }
    #[test]
    fn failed_start_or_reopen_ends_the_recovery_activity() {
        let mut state = RecoveryState::new(ConnectionState::Connecting);
        state.activity = RecoveryActivity::StartingCore;
        state.set_connection(ConnectionState::Failed(Failure::new(
            FailureKind::CoreNotRunning,
        )));
        assert_eq!(state.activity, RecoveryActivity::Idle);
        assert!(state.observe_connection(ConnectionState::Connecting));
        state.activity = RecoveryActivity::StartingCore;
        state.set_connection(ConnectionState::Connecting);
        assert_eq!(state.activity, RecoveryActivity::Idle);
        assert!(state.observe_connection(ConnectionState::Connecting));
    }
}
