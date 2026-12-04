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
use gpui_kit::{AnyWindowHandle, AppContext as _, Bounds, Entity, Size, px, size};
use snafu::ResultExt as _;
use std::{
    cell::RefCell,
    rc::{Rc, Weak},
};

/// Initial size of the main shell window.
const MAIN_WINDOW_SIZE: Size<f32> = Size {
    width: 1280.,
    height: 800.,
};

#[derive(Debug)]
pub(super) struct UiWindow {
    handle: AnyWindowHandle,
    view: Entity<LaunchWindow>,
}
impl UiWindow {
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
        cx: &mut gpui_kit::App,
    ) -> Result<Self, RunUiError> {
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
        gpui_kit::open_window(window_options(title, bounds, cx), cx, move |window, cx| {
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
                let mut view = LaunchWindow::new(state, text_scale, query_generations, window, cx);
                view.initialize(window, cx);
                view
            })
        })
        .context(CallGpuiSnafu)
        .context(OpenWindowSnafu)
        .map(|opened| UiWindow {
            handle: opened.0,
            view: opened.1,
        })
    }
}
