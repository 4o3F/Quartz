//! Resident and prewarm lifecycle; the single routing point for link events.

use super::{
    hwnd::{native_window, show_native_window},
    recovery_window::LaunchWindow,
    single_instance::RunUiError,
    state::LaunchState,
    window::{PendingWindow, UiWindow, WindowRequest},
};
use crate::{
    format::Formatter,
    link::{ConnectionState, Link, LinkEvent},
    prewarm::{
        LastWindowAction, PrewarmAction, PrewarmGate, SessionLifecycle, ShowWindowDecision,
        WindowCloseDecision, WindowPresence,
    },
};
use quartz_protocol::ControlOp;
use std::{
    cell::RefCell,
    rc::{Rc, Weak},
};

pub(super) struct UiSession {
    self_ref: Weak<RefCell<Self>>,
    deferred_error: Rc<RefCell<Option<RunUiError>>>,
    state: Rc<RefCell<LaunchState>>,
    window: Option<UiWindow>,
    pending_window: Option<PendingWindow>,
    pending_events: Vec<LinkEvent>,
    gate: PrewarmGate,
    policy: crate::instance::InstancePolicy,
    lifecycle: SessionLifecycle,
    query_generations: crate::app::QueryGenerations,
}
impl UiSession {
    pub(super) fn new(
        deferred_error: Rc<RefCell<Option<RunUiError>>>,
        formatter: Formatter,
        connection: ConnectionState,
        link: Option<Link>,
        policy: crate::instance::InstancePolicy,
    ) -> Rc<RefCell<Self>> {
        Rc::new_cyclic(|self_ref| {
            RefCell::new(Self {
                self_ref: self_ref.clone(),
                deferred_error,
                state: Rc::new(RefCell::new(LaunchState::new(formatter, connection, link))),
                window: None,
                pending_window: None,
                pending_events: Vec::new(),
                gate: PrewarmGate::Hidden,
                policy,
                lifecycle: SessionLifecycle::Running,
                query_generations: Default::default(),
            })
        })
    }

    fn effective_resident(&self) -> quartz_schema::settings::ResidentEnabled {
        if self.policy == crate::instance::InstancePolicy::CoreError {
            quartz_schema::settings::ResidentEnabled::Disabled
        } else {
            self.state
                .borrow()
                .snapshot()
                .map_or(quartz_schema::settings::ResidentEnabled::Enabled, |state| {
                    state.ui_resident
                })
        }
    }
    pub(super) fn close_decision(&self) -> WindowCloseDecision {
        WindowCloseDecision::decide(
            self.lifecycle,
            self.effective_resident(),
            self.state.borrow().connection(),
        )
    }
    pub(super) fn finish_hide(&mut self, cx: &mut gpui_kit::App) -> WindowCloseDecision {
        let opening = self.pending_window.is_some();
        self.cancel_pending_window(cx);
        if let Some(window) = &self.window {
            window.view().update(cx, |view, cx| view.prepare_hide(cx));
            if let Some(generations) = window.view().read(cx).query_generations(cx) {
                self.query_generations = generations;
            }
        }
        self.gate = PrewarmGate::Hidden;
        let Some(link) = self.state.borrow().link() else {
            tracing::warn!("resident UI has no pipe handle; destroying window and exiting");
            self.lifecycle = SessionLifecycle::Stopping;
            return WindowCloseDecision::Destroy;
        };
        if let Err(error) = link.hidden() {
            tracing::warn!(%error, "could not queue UI hidden notification; destroying window and exiting");
            self.lifecycle = SessionLifecycle::Stopping;
            return WindowCloseDecision::Destroy;
        }
        if opening {
            WindowCloseDecision::Destroy
        } else {
            WindowCloseDecision::Hide
        }
    }
    fn cancel_pending_window(&mut self, cx: &mut gpui_kit::App) {
        if let Some(pending) = self.pending_window.take() {
            pending.cancel(cx);
        }
        self.pending_events.clear();
        if self.gate == PrewarmGate::Opening {
            self.gate = PrewarmGate::Hidden;
        }
    }
    fn destroy_existing_window(&mut self, cx: &mut gpui_kit::App) {
        self.cancel_pending_window(cx);
        if let Some(window) = self.window.take() {
            if let Some(generations) = window.view().read(cx).query_generations(cx) {
                self.query_generations = generations;
            }
            if let Err(error) = window
                .handle()
                .update(cx, |_, window, _| window.remove_window())
            {
                tracing::warn!(%error, "could not destroy previous UI window");
            }
        }
    }
    fn shutdown_and_quit(&mut self, cx: &mut gpui_kit::App) {
        self.lifecycle = SessionLifecycle::Stopping;
        self.destroy_existing_window(cx);
        cx.quit();
    }
    fn create_window(&mut self, cx: &mut gpui_kit::App) -> Result<(), RunUiError> {
        if self.pending_window.is_some() || self.lifecycle != SessionLifecycle::Running {
            return Ok(());
        }
        let request = Rc::new(WindowRequest::default());
        let task = UiWindow::open(
            Rc::clone(&self.state),
            self.query_generations,
            self.self_ref.clone(),
            Rc::clone(&request),
            cx,
        )?;
        let session = self.self_ref.clone();
        let completion = Rc::clone(&request);
        // Retain the continuation: dropping it cancels the asynchronous window request.
        let task = cx.spawn(async move |cx| {
            let result = task.await;
            cx.update(|cx| {
                let Some(session) = session.upgrade() else {
                    if let Ok(window) = result {
                        window.remove(cx);
                    }
                    return;
                };
                session.borrow_mut().finish_open(completion, result, cx);
            });
        });
        self.pending_window = Some(PendingWindow::new(task, request, cx));
        self.gate = PrewarmGate::Opening;
        Ok(())
    }
    fn finish_open(
        &mut self,
        request: Rc<WindowRequest>,
        result: Result<UiWindow, RunUiError>,
        cx: &mut gpui_kit::App,
    ) {
        let current = self
            .pending_window
            .as_ref()
            .is_some_and(|pending| Rc::ptr_eq(&pending.request, &request));
        if !current {
            if let Ok(window) = result {
                window.remove(cx);
            }
            return;
        }
        match result {
            Ok(window) if self.gate.finish_open(self.lifecycle) => {
                if let Some(pending) = self.pending_window.take() {
                    pending.accept();
                }
                let handle = window.handle();
                let view = window.view().clone();
                self.window = Some(window);
                let events = std::mem::take(&mut self.pending_events);
                if let Err(error) = handle.update(cx, |_, window, cx| {
                    view.update(cx, |view, cx| {
                        for event in events {
                            Self::deliver(event, view, window, cx);
                        }
                    });
                }) {
                    tracing::debug!(%error, "UI window closed before pending event delivery");
                    self.last_window_closed(cx);
                }
            }
            Ok(window) => {
                if let Some(pending) = self.pending_window.take() {
                    pending.accept();
                }
                self.cancel_pending_window(cx);
                window.remove(cx);
            }
            Err(error) => {
                tracing::error!(%error, "could not open UI window");
                self.cancel_pending_window(cx);
                *self.deferred_error.borrow_mut() = Some(error);
                self.lifecycle = SessionLifecycle::Stopping;
                cx.quit();
            }
        }
    }
    fn is_running_opened(&self) -> bool {
        self.lifecycle == SessionLifecycle::Running && self.gate == PrewarmGate::Opened
    }
    fn recover_show_failure(&mut self, cx: &mut gpui_kit::App) {
        if !self.is_running_opened() {
            return;
        }
        self.destroy_existing_window(cx);
        if let Err(error) = self.create_window(cx) {
            tracing::error!(%error, "could not recreate UI window after show failure");
            *self.deferred_error.borrow_mut() = Some(error);
            self.lifecycle = SessionLifecycle::Stopping;
            cx.quit();
        }
    }
    fn reuse_window(&mut self, cx: &mut gpui_kit::App) -> Result<(), RunUiError> {
        if self.pending_window.is_some() {
            return Ok(());
        }
        let Some(existing) = &self.window else {
            return self.create_window(cx);
        };
        let handle = existing.handle();
        let view = existing.view().clone();
        let prepared = handle.update(cx, |_, window, cx| {
            let hwnd = native_window(window);
            if hwnd.is_ok() {
                view.update(cx, |view, cx| {
                    view.reopen(window, cx);
                });
            }
            hwnd
        });
        let hwnd = match prepared {
            Ok(Ok(hwnd)) => hwnd,
            Ok(Err(error)) => {
                tracing::warn!(%error, "could not read native handle for hidden UI window; recreating window");
                self.destroy_existing_window(cx);
                return self.create_window(cx);
            }
            Err(error) => {
                tracing::warn!(%error, "hidden UI window is no longer available; opening a new window");
                self.window = None;
                return self.create_window(cx);
            }
        };
        self.gate = PrewarmGate::Opened;
        let session = self.self_ref.clone();
        cx.spawn(async move |cx| {
            // Run `ShowWindow(SW_SHOW)` outside GPUI's `AppCell` borrow because `WM_SHOWWINDOW`
            // synchronously invokes `draw_window` on Windows.
            let should_show = session
                .upgrade()
                .is_some_and(|session| session.borrow().is_running_opened());
            if !should_show {
                return;
            }
            if let Err(error) = show_native_window(hwnd) {
                tracing::warn!(%error, "could not show hidden resident UI window; recreating window");
                cx.update(|cx| {
                    if let Some(session) = session.upgrade() {
                        session.borrow_mut().recover_show_failure(cx);
                    }
                });
                return;
            }
            cx.update(|cx| {
                let still_open = session
                    .upgrade()
                    .is_some_and(|session| session.borrow().is_running_opened());
                if !still_open {
                    return;
                }
                if let Err(error) = handle.update(cx, |_, window, cx| {
                    // GPUI restores minimized Windows windows before requesting foreground activation.
                    window.activate_window();
                    cx.activate(true);
                }) {
                    tracing::warn!(%error, "could not activate reused UI window");
                }
            });
        })
        .detach();
        Ok(())
    }
    pub(super) fn open(&mut self, cx: &mut gpui_kit::App) -> Result<(), RunUiError> {
        if self.lifecycle != SessionLifecycle::Running {
            return Ok(());
        }
        let presence = if self.pending_window.is_some() {
            WindowPresence::Opening
        } else {
            WindowPresence::from_option(self.window.as_ref())
        };
        match ShowWindowDecision::decide(presence) {
            ShowWindowDecision::CreateWindow => self.create_window(cx),
            ShowWindowDecision::WaitForOpening => Ok(()),
            ShowWindowDecision::ReuseWindow => self.reuse_window(cx),
        }
    }
    pub(super) fn last_window_closed(&mut self, cx: &mut gpui_kit::App) {
        if self.lifecycle == SessionLifecycle::Stopping {
            self.cancel_pending_window(cx);
            self.window = None;
            cx.quit();
            return;
        }
        let Some(window) = self.window.take() else {
            return;
        };
        if let Some(generations) = window.view().read(cx).query_generations(cx) {
            self.query_generations = generations;
        }
        drop(window);
        let resident = self.effective_resident();
        match LastWindowAction::decide(resident, self.state.borrow().connection()) {
            LastWindowAction::Quit => {
                self.lifecycle = SessionLifecycle::Stopping;
                cx.quit();
            }
            LastWindowAction::HideAndNotify => {
                self.gate = PrewarmGate::Hidden;
                if let Some(link) = self.state.borrow().link() {
                    if let Err(error) = link.hidden() {
                        tracing::warn!(%error, "could not queue UI hidden notification");
                        self.lifecycle = SessionLifecycle::Stopping;
                        cx.quit();
                    }
                } else {
                    tracing::warn!("resident UI has no pipe handle; exiting");
                    cx.quit();
                }
            }
        }
    }
    pub(super) fn receive(
        &mut self,
        event: LinkEvent,
        cx: &mut gpui_kit::App,
    ) -> Result<(), RunUiError> {
        if self.lifecycle != SessionLifecycle::Running {
            return Ok(());
        }
        let event = match event {
            LinkEvent::OpenReview(intent) => {
                self.open(cx)?;
                if self.pending_window.is_some() {
                    self.pending_events.push(LinkEvent::OpenReview(intent));
                    return Ok(());
                }
                if let Some(window) = &self.window {
                    let view = window.view().clone();
                    let _ = window.handle().update(cx, |_, window, cx| {
                        view.update(cx, |view, cx| {
                            Self::deliver(LinkEvent::OpenReview(intent), view, window, cx)
                        })
                    });
                }
                return Ok(());
            }
            event => event,
        };
        match &event {
            LinkEvent::Connection(connection) => {
                self.state.borrow_mut().set_connection(connection.clone())
            }
            LinkEvent::State(snapshot) => self.state.borrow_mut().apply_snapshot(snapshot.clone()),
            LinkEvent::Disconnected | LinkEvent::Control(ControlOp::UiShutdown) => {
                self.lifecycle = SessionLifecycle::Stopping;
            }
            _ => {}
        }
        match self.gate {
            PrewarmGate::Hidden => match self.gate.receive(&event) {
                PrewarmAction::Wait => {}
                PrewarmAction::Open => self.open(cx)?,
                PrewarmAction::Quit => self.shutdown_and_quit(cx),
            },
            PrewarmGate::Opening => match self.gate.receive(&event) {
                PrewarmAction::Quit => self.shutdown_and_quit(cx),
                PrewarmAction::Wait => {
                    if !matches!(
                        event,
                        LinkEvent::Control(ControlOp::UiShow | ControlOp::UiActivate)
                    ) {
                        self.pending_events.push(event);
                    }
                }
                PrewarmAction::Open => self.open(cx)?,
            },
            PrewarmGate::Opened => {
                let action = event.window_action();
                if let Some(window) = &self.window {
                    let view = window.view().clone();
                    if let Err(error) = window.handle().update(cx, |_, window, cx| {
                        view.update(cx, |view, cx| Self::deliver(event, view, window, cx))
                    }) {
                        tracing::debug!(%error, "UI window closed before event delivery");
                        self.last_window_closed(cx);
                        match action {
                            crate::link::WindowAction::Quit => self.shutdown_and_quit(cx),
                            crate::link::WindowAction::Activate
                                if self.lifecycle == SessionLifecycle::Running =>
                            {
                                self.open(cx)?
                            }
                            crate::link::WindowAction::Activate
                            | crate::link::WindowAction::Observe => {}
                        }
                    }
                } else {
                    self.gate = PrewarmGate::Hidden;
                    match self.gate.receive(&event) {
                        PrewarmAction::Wait => {}
                        PrewarmAction::Open => self.open(cx)?,
                        PrewarmAction::Quit => self.shutdown_and_quit(cx),
                    }
                }
            }
        }
        Ok(())
    }
    fn deliver(
        event: LinkEvent,
        view: &mut LaunchWindow,
        window: &mut gpui_kit::Window,
        cx: &mut gpui_kit::Context<LaunchWindow>,
    ) {
        match event {
            LinkEvent::Connection(state) => {
                view.connection_changed(state, cx);
            }
            LinkEvent::Selfreg(snapshot) => {
                view.with_shell(cx, |shell, cx| shell.selfreg_changed(snapshot, cx));
            }
            LinkEvent::SelfregConflict => {
                view.with_shell(cx, |shell, cx| shell.selfreg_conflict(cx));
            }
            LinkEvent::State(snapshot) => view.apply_snapshot(snapshot, window, cx),
            LinkEvent::DetailLoading { generation } => {
                view.with_shell(cx, |shell, cx| shell.detail_loading(generation, cx));
            }
            LinkEvent::DetailProgress {
                generation,
                progress,
            } => {
                view.with_shell(cx, |shell, cx| {
                    shell.detail_progress(generation, progress, cx)
                });
            }
            LinkEvent::DetailLoaded { generation, result } => {
                view.with_shell(cx, |shell, cx| shell.detail_loaded(generation, result, cx));
            }
            LinkEvent::Day(changed) => {
                view.with_shell(cx, |shell, cx| shell.day_changed(changed.date, cx));
            }
            LinkEvent::DayLoading { generation } => {
                view.with_shell(cx, |shell, cx| shell.day_loading(generation, cx));
            }
            LinkEvent::DayLoaded { generation, result } => {
                view.with_shell(cx, |shell, cx| shell.day_loaded(generation, result, cx));
            }
            LinkEvent::Control(ControlOp::UiShutdown) | LinkEvent::Disconnected => {
                return LaunchWindow::quit(cx);
            }
            LinkEvent::OpenReview(intent) => view.open_review(intent, window, cx),
            LinkEvent::Control(ControlOp::UiShow | ControlOp::UiActivate) => {
                return view.activate(window, cx);
            }
        }
        cx.notify();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::instance::InstancePolicy;
    use quartz_i18n::Language;
    use quartz_schema::{CoreVersion, InstanceId};

    #[test]
    fn core_error_windows_are_destroyed_even_with_a_connected_link() {
        for (policy, expected) in [
            (InstancePolicy::CoreError, WindowCloseDecision::Destroy),
            (InstancePolicy::Required, WindowCloseDecision::Hide),
        ] {
            let session = UiSession::new(
                Rc::new(RefCell::new(None)),
                Formatter::new(Language::English),
                ConnectionState::Connected {
                    instance_id: InstanceId("launch-test".into()),
                    core_version: CoreVersion("test".into()),
                },
                None,
                policy,
            );
            assert_eq!(session.borrow().close_decision(), expected);
            session.borrow_mut().lifecycle = SessionLifecycle::Stopping;
            assert_eq!(
                session.borrow().close_decision(),
                WindowCloseDecision::Destroy
            );
        }
    }
    #[test]
    fn latest_snapshot_controls_resident_close_and_survives_reconnection() {
        use quartz_schema::{
            settings::ResidentEnabled,
            state::{StateSnapshot, UiLanguage},
        };
        let connected = ConnectionState::Connected {
            instance_id: InstanceId("launch-test".into()),
            core_version: CoreVersion("test".into()),
        };
        let session = UiSession::new(
            Rc::new(RefCell::new(None)),
            Formatter::new(Language::English),
            connected.clone(),
            None,
            InstancePolicy::Required,
        );
        let snapshot = StateSnapshot {
            ui_resident: ResidentEnabled::Disabled,
            logical_date: jiff::civil::date(2026, 11, 21),
            timed_policies: Default::default(),
            foreground: None,
            recording: true,
            stop_reason: None,
            browser_streams: vec![],
            ui_language: UiLanguage::English,
            locale: None,
        };
        session
            .borrow()
            .state
            .borrow_mut()
            .apply_snapshot(snapshot.clone());
        assert_eq!(
            session.borrow().close_decision(),
            WindowCloseDecision::Destroy
        );
        session
            .borrow()
            .state
            .borrow_mut()
            .set_connection(ConnectionState::Connecting);
        session
            .borrow()
            .state
            .borrow_mut()
            .set_connection(connected);
        assert_eq!(
            session.borrow().close_decision(),
            WindowCloseDecision::Destroy
        );
        session
            .borrow()
            .state
            .borrow_mut()
            .apply_snapshot(StateSnapshot {
                ui_resident: ResidentEnabled::Enabled,
                ..snapshot
            });
        assert_eq!(session.borrow().close_decision(), WindowCloseDecision::Hide);
    }
}
