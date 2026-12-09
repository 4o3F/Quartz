//! Preview window construction, asynchronous error reporting and off-screen placement.

use std::{cell::Cell, rc::Rc};

use gpui_kit::{
    AnyWindowHandle, App, AppContext as _, Bounds, Context, Entity, IntoElement,
    ParentElement as _, Pixels, Render, Size, Styled as _, Task, Window, WindowOptions,
    component::ActiveTheme as _, div, px,
};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use snafu::ResultExt as _;
use windows::Win32::{
    Foundation::HWND,
    UI::WindowsAndMessaging::{
        SW_SHOWNOACTIVATE, SWP_NOACTIVATE, SWP_NOSIZE, SWP_NOZORDER, SetWindowPos, ShowWindow,
    },
};

use super::{
    ErrorPreviewState, ForeignHandleSnafu, GetHandleSnafu, HOVER_POSITION, LoadThemeSnafu,
    MoveWindowSnafu, OpenWindowSnafu, PlaceWindowError, PreviewOptions, PreviewPlacement,
    PreviewState, ReadTextScaleSnafu, ResizeWindowSnafu, RunPreviewError,
};
use crate::{
    app::{
        self, AppShell, ShellInit,
        runtime::{CallGpuiSnafu, GpuiFailure, ThemeBundle, run_gpui, window_options},
    },
    format::{Formatter, Msg},
    model::{SegmentId, preview::sample::SampleDay},
    text_scale::{LiveTextScale, TextScaleSource},
};

/// A screen coordinate outside every display.
const FAR_AWAY: i32 = -32000;

impl PreviewOptions {
    /// Opens the main window on the sample day and runs until it closes.
    ///
    /// # Errors
    /// Returns theme loading, window creation and placement failures.
    pub fn run(self) -> Result<(), RunPreviewError> {
        let mut theme = ThemeBundle::embedded().context(LoadThemeSnafu)?;
        theme.preview = self.material;
        let sample = SampleDay::new();
        let initial = self.state.initial_view(&sample);
        let tokens = theme.tokens();
        let text_scale_source = self
            .text_scale
            .map_or(TextScaleSource::System, TextScaleSource::Fixed);
        run_gpui(
            self.language,
            self.appearance,
            theme,
            app::WindowClosePolicy::Quit,
            move |report, cx| {
                // The system setting is read through WinRT, which would initialize COM on this thread
                // as a multithreaded apartment if GPUI had not made it a single-threaded one first.
                let init = ShellInit {
                    day: sample.day,
                    formatter: Formatter::new(self.language),
                    tokens,
                    page: self.state.page(),
                    details: initial.details,
                    range: self.state.range(),
                    text_scale: LiveTextScale::read(text_scale_source)
                        .context(ReadTextScaleSnafu)?,
                };
                match self.state {
                    PreviewState::Error(state) => {
                        self.open_error_window(state, init.text_scale, report, cx)
                    }
                    _ => self.open_window(init, initial.hover, report, cx),
                }
                Ok(())
            },
        )
    }

    fn open_error_window(
        self,
        state: ErrorPreviewState,
        scale: LiveTextScale,
        report: GpuiFailure<RunPreviewError>,
        cx: &mut App,
    ) {
        let window_size = self.size.content_size();
        let visible = self.placement == PreviewPlacement::Visible;
        let formatter = Formatter::new(self.language);
        let options = WindowOptions {
            focus: visible,
            show: visible,
            ..window_options(
                formatter.text(Msg::AppName),
                Bounds::centered(None, window_size, cx),
                cx,
            )
        };
        let placement: Rc<Cell<Option<PlaceWindowError>>> = Rc::new(Cell::new(None));
        let placement_failure = Rc::clone(&placement);
        let task = gpui_kit::open_window(options, cx, move |window, cx| {
            if !visible && let Err(error) = place_offscreen(window) {
                placement_failure.set(Some(error));
            }
            self.appearance.observe(window, cx);
            cx.new(|cx| {
                let screen = cx.new(|cx| {
                    let mut screen = app::failure_screen::FailureScreen::new(
                        state.failure(),
                        formatter,
                        scale.current(),
                    );
                    if matches!(
                        state,
                        ErrorPreviewState::CoreNotRunningExpanded
                            | ErrorPreviewState::ConnectFailedExpanded
                            | ErrorPreviewState::OtherSessionExpanded
                            | ErrorPreviewState::CoreNotRunningStartingExpanded
                    ) {
                        screen.expand_preview_details();
                    }
                    if matches!(
                        state,
                        ErrorPreviewState::CoreNotRunningStarting
                            | ErrorPreviewState::CoreNotRunningStartingExpanded
                    ) {
                        screen
                            .set_activity(app::failure_screen::RecoveryActivity::StartingCore, cx);
                    }
                    screen
                });
                cx.subscribe(&screen, |_, _, action, cx| {
                    if *action == crate::failure::FailureAction::Exit {
                        cx.quit();
                    }
                })
                .detach();
                ErrorPreviewWindow {
                    screen,
                    formatter,
                    scale,
                }
            })
        });
        finish_open(task, placement, visible, window_size, report, cx);
    }

    /// Opens the shell window, off-screen when asked, with the tooltip of `hover` showing.
    fn open_window(
        self,
        init: ShellInit,
        hover: Option<SegmentId>,
        report: GpuiFailure<RunPreviewError>,
        cx: &mut App,
    ) {
        let window_size = self.size.content_size();
        // GPUI moves bounds outside every display back onto the primary one, so the window is
        // created on-screen but hidden and moved away before it is first shown.
        let bounds = Bounds::centered(None, window_size, cx);
        let visible = self.placement == PreviewPlacement::Visible;
        let options = WindowOptions {
            focus: visible,
            show: visible,
            ..window_options(init.formatter.text(Msg::AppName), bounds, cx)
        };
        let placement: Rc<Cell<Option<PlaceWindowError>>> = Rc::new(Cell::new(None));
        let placement_failure = Rc::clone(&placement);
        let task = gpui_kit::open_window(options, cx, move |window, cx| {
            if self.placement == PreviewPlacement::Offscreen
                && let Err(error) = place_offscreen(window)
            {
                placement_failure.set(Some(error));
            }
            self.appearance.observe(window, cx);
            cx.new(|cx| {
                app::system_theme::SystemTheme::observe_activation(window, cx);
                let mut shell = AppShell::new(init, window, cx);
                shell.configure_preview(self.state, self.scroll_y, window, cx);
                if let Some(segment) = hover {
                    shell.show_tooltip(segment, HOVER_POSITION, cx);
                }
                shell
            })
        });
        finish_open(task, placement, visible, window_size, report, cx);
    }
}

fn finish_open<V: Render>(
    task: Task<anyhow::Result<(AnyWindowHandle, Entity<V>)>>,
    placement: Rc<Cell<Option<PlaceWindowError>>>,
    visible: bool,
    window_size: Size<Pixels>,
    report: GpuiFailure<RunPreviewError>,
    cx: &mut App,
) {
    // Placement and resizing must wait until the asynchronous open has registered the window.
    cx.spawn(async move |cx| {
        let result = task.await.context(CallGpuiSnafu).context(OpenWindowSnafu);
        cx.update(|cx| {
            let result = result.and_then(|(handle, _)| {
                if let Some(error) = placement.take() {
                    return Err(RunPreviewError::PlaceWindow { source: error });
                }
                if visible {
                    return Ok(());
                }
                // The hidden window comes up with GPUI's default size and the DPI of wherever it was
                // moved; restore the requested content size once GPUI has registered it.
                handle
                    .update(cx, |_, window, _| {
                        window.resize(window_size);
                        window.refresh();
                    })
                    .context(CallGpuiSnafu)
                    .context(ResizeWindowSnafu)
            });
            if let Err(error) = result {
                report.fail(error, cx);
            }
        });
    })
    .detach();
}

#[derive(Debug)]
struct ErrorPreviewWindow {
    screen: Entity<app::failure_screen::FailureScreen>,
    formatter: Formatter,
    scale: LiveTextScale,
}
impl Render for ErrorPreviewWindow {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let tokens = app::system_theme::SystemTheme::tokens(cx);
        let ui = app::Widgets::new(&tokens, cx.theme().mode, self.scale.current());
        self.screen.update(cx, |screen, cx| {
            screen.set_format(self.formatter, self.scale.current(), cx)
        });
        div()
            .flex()
            .flex_col()
            .size_full()
            .bg(ui.palette.window_background)
            .text_color(ui.palette.text_primary)
            .child(ui.title_bar(self.formatter.text(Msg::AppName), window))
            .child(div().flex_1().min_h(px(0.)).child(self.screen.clone()))
    }
}

/// Moves the hidden `window` outside every display, then shows it without activating it.
fn place_offscreen(window: &Window) -> Result<(), PlaceWindowError> {
    let handle = HasWindowHandle::window_handle(window).context(GetHandleSnafu)?;
    let RawWindowHandle::Win32(handle) = handle.as_raw() else {
        return ForeignHandleSnafu.fail();
    };
    let hwnd = HWND(std::ptr::with_exposed_provenance_mut(
        handle.hwnd.get().cast_unsigned(),
    ));
    // SAFETY: `hwnd` is the live top-level window of this process, taken from GPUI just now; the
    // call only moves it, and the flags forbid resizing, restacking and activation.
    unsafe {
        SetWindowPos(
            hwnd,
            None,
            FAR_AWAY,
            FAR_AWAY,
            0,
            0,
            SWP_NOACTIVATE | SWP_NOZORDER | SWP_NOSIZE,
        )
    }
    .context(MoveWindowSnafu)?;
    // SAFETY: the same live window handle; SW_SHOWNOACTIVATE shows it without taking focus. The
    // return value is the previous visibility, not an error.
    let _ = unsafe { ShowWindow(hwnd, SW_SHOWNOACTIVATE) };
    Ok(())
}
