//! GPUI window construction and the native close callback.

use super::{
    hwnd::hide_native_window,
    recovery_window::LaunchWindow,
    session::UiSession,
    single_instance::{OpenWindowSnafu, ReadTextScaleSnafu, RunUiError},
    state::LaunchState,
};
use crate::{
    app::{Appearance, CallGpuiSnafu, window_options},
    format::Msg,
    prewarm::WindowCloseDecision,
    text_scale::{LiveTextScale, TextScaleSource},
};
use gpui_kit::{AnyWindowHandle, AppContext as _, Bounds, Entity, Size, Task, px, size};
use snafu::ResultExt as _;
use std::{
    cell::{Cell, RefCell},
    rc::{Rc, Weak},
};

/// Initial size of the main shell window.
const MAIN_WINDOW_SIZE: Size<f32> = Size {
    width: 1280.,
    height: 800.,
};

/// Tracks the native window even between its creation and the task's completion.
#[derive(Default)]
pub(super) struct WindowRequest {
    cancelled: Cell<bool>,
    handle: Cell<Option<AnyWindowHandle>>,
}
impl WindowRequest {
    fn record(&self, window: &mut gpui_kit::Window, cx: &mut gpui_kit::App) {
        let handle = window.window_handle();
        if self.cancelled.get() {
            cx.defer(move |cx| remove_window(handle, cx));
        } else {
            self.handle.set(Some(handle));
        }
    }
}

pub(super) struct PendingWindow {
    _task: Task<()>,
    pub(super) request: Rc<WindowRequest>,
    cx: gpui_kit::AsyncApp,
}
impl PendingWindow {
    pub(super) fn new(task: Task<()>, request: Rc<WindowRequest>, cx: &gpui_kit::App) -> Self {
        Self {
            _task: task,
            request,
            cx: cx.to_async(),
        }
    }
    pub(super) fn accept(self) {
        self.request.handle.set(None);
    }
    pub(super) fn cancel(self, cx: &mut gpui_kit::App) {
        self.request.cancelled.set(true);
        if let Some(handle) = self.request.handle.take() {
            remove_window(handle, cx);
        }
    }
}
impl Drop for PendingWindow {
    fn drop(&mut self) {
        // Cancelling the continuation also cancels the open task it owns. A native window may
        // already exist before that task returns, so retain its handle until acceptance.
        self.request.cancelled.set(true);
        if let Some(handle) = self.request.handle.take() {
            self.cx
                .spawn(async move |cx| {
                    if let Err(error) = handle.update(cx, |_, window, _| window.remove_window()) {
                        tracing::debug!(%error, "pending UI window was already removed");
                    }
                })
                .detach();
        }
    }
}

fn remove_window(handle: AnyWindowHandle, cx: &mut gpui_kit::App) {
    if let Err(error) = handle.update(cx, |_, window, _| window.remove_window()) {
        tracing::debug!(%error, "UI window was already removed");
    }
}

#[derive(Debug)]
pub(super) struct UiWindow {
    handle: AnyWindowHandle,
    view: Entity<LaunchWindow>,
}
impl UiWindow {
    pub(super) fn remove(self, cx: &mut gpui_kit::App) {
        remove_window(self.handle, cx);
    }
    pub(super) fn handle(&self) -> AnyWindowHandle {
        self.handle
    }
    pub(super) fn view(&self) -> &Entity<LaunchWindow> {
        &self.view
    }

    pub(super) fn open(
        state: Rc<RefCell<LaunchState>>,
        query_generations: crate::app::QueryGenerations,
        session: Weak<RefCell<UiSession>>,
        request: Rc<WindowRequest>,
        cx: &mut gpui_kit::App,
    ) -> Result<Task<Result<Self, RunUiError>>, RunUiError> {
        let formatter = state.borrow().formatter();
        let appearance = Appearance::System;
        let text_scale =
            LiveTextScale::read(TextScaleSource::System).context(ReadTextScaleSnafu)?;
        let title = formatter.text(Msg::AppName);
        let bounds = Bounds::centered(
            None,
            size(px(MAIN_WINDOW_SIZE.width), px(MAIN_WINDOW_SIZE.height)),
            cx,
        );
        let task =
            gpui_kit::open_window(window_options(title, bounds, cx), cx, move |window, cx| {
                request.record(window, cx);
                appearance.observe(window, cx);
                window.on_window_should_close(cx, move |window, cx| {
                let Some(session) = session.upgrade() else {
                    return true;
                };
                let decision = {
                    let session = session.borrow();
                    session.close_decision()
                };
                let outcome = match decision {
                    WindowCloseDecision::Destroy => WindowCloseDecision::Destroy,
                    WindowCloseDecision::Hide => match hide_native_window(window) {
                        Ok(()) => session.borrow_mut().finish_hide(cx),
                        Err(error) => {
                            tracing::warn!(
                                %error,
                                "could not hide resident UI window; falling back to destroying it"
                            );
                            WindowCloseDecision::Destroy
                        }
                    },
                };
                matches!(outcome, WindowCloseDecision::Destroy)
            });
                cx.new(|cx| {
                    crate::app::system_theme::SystemTheme::observe_activation(window, cx);
                    cx.observe_window_activation(window, |this: &mut LaunchWindow, _, cx| {
                        this.refresh_text_scale(cx);
                    })
                    .detach();
                    let mut view =
                        LaunchWindow::new(state, text_scale, query_generations, window, cx);
                    view.initialize(window, cx);
                    view
                })
            });
        Ok(cx.spawn(async move |_| {
            let (handle, view) = task.await.context(CallGpuiSnafu).context(OpenWindowSnafu)?;
            Ok(UiWindow { handle, view })
        }))
    }
}
