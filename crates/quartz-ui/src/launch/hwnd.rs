//! Safe window visibility operations around the Win32 handle boundary.

use gpui_kit::Window;
use raw_window_handle::{HandleError, HasWindowHandle, RawWindowHandle};
use snafu::{ResultExt as _, Snafu};
use windows::Win32::{
    Foundation::HWND,
    UI::WindowsAndMessaging::{
        IsWindow, IsWindowVisible, SHOW_WINDOW_CMD, SW_HIDE, SW_SHOW, ShowWindow,
    },
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum NativeVisibility {
    Hidden,
    Visible,
}
impl NativeVisibility {
    const fn command(self) -> SHOW_WINDOW_CMD {
        match self {
            Self::Hidden => SW_HIDE,
            Self::Visible => SW_SHOW,
        }
    }
    const fn from_visible(visible: bool) -> Self {
        if visible { Self::Visible } else { Self::Hidden }
    }
}

#[derive(Debug, Snafu)]
pub(super) enum WindowVisibilityError {
    #[snafu(display("GPUI did not expose a native window handle"))]
    GetWindowHandle { source: HandleError },
    #[snafu(display("the window handle is not a Win32 handle"))]
    RequireWin32Handle,
    #[snafu(display("the Win32 window handle is no longer valid"))]
    InvalidWindowHandle,
    #[snafu(display("Win32 ShowWindow left visibility {actual:?} instead of {expected:?}"))]
    UnexpectedVisibility {
        expected: NativeVisibility,
        actual: NativeVisibility,
    },
}

#[derive(Debug, Clone, Copy)]
pub(super) struct NativeWindow(HWND);

pub(super) fn native_window(window: &Window) -> Result<NativeWindow, WindowVisibilityError> {
    let handle = HasWindowHandle::window_handle(window).context(GetWindowHandleSnafu)?;
    let RawWindowHandle::Win32(handle) = handle.as_raw() else {
        return RequireWin32HandleSnafu.fail();
    };
    Ok(NativeWindow(HWND(std::ptr::with_exposed_provenance_mut(
        handle.hwnd.get().cast_unsigned(),
    ))))
}

fn set_native_visibility(
    hwnd: HWND,
    visibility: NativeVisibility,
) -> Result<(), WindowVisibilityError> {
    // SAFETY: `IsWindow` safely validates any HWND value without dereferencing it.
    if !unsafe { IsWindow(Some(hwnd)) }.as_bool() {
        return InvalidWindowHandleSnafu.fail();
    }
    // SAFETY: `hwnd` was just validated as a live Win32 window owned by this thread.
    // `ShowWindow`'s return value reports previous visibility rather than success or failure.
    let _ = unsafe { ShowWindow(hwnd, visibility.command()) };
    // SAFETY: `hwnd` is a live Win32 window owned by this thread.
    let actual = NativeVisibility::from_visible(unsafe { IsWindowVisible(hwnd) }.as_bool());
    if actual != visibility {
        return UnexpectedVisibilitySnafu {
            expected: visibility,
            actual,
        }
        .fail();
    }
    Ok(())
}

pub(super) fn hide_native_window(window: &Window) -> Result<(), WindowVisibilityError> {
    set_native_visibility(native_window(window)?.0, NativeVisibility::Hidden)
}

pub(super) fn show_native_window(window: NativeWindow) -> Result<(), WindowVisibilityError> {
    set_native_visibility(window.0, NativeVisibility::Visible)
}
