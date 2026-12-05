//! Lazy HICON cache built from the procedural Phase tray mark.

use std::collections::HashMap;

use windows::{
    Win32::{
        Foundation::{ERROR_SUCCESS, HWND},
        Graphics::Gdi::{self, BI_RGB, BITMAPINFO, BITMAPINFOHEADER, DIB_RGB_COLORS, HBITMAP},
        System::Registry::{HKEY_CURRENT_USER, RRF_RT_REG_DWORD, RegGetValueW},
        UI::{
            HiDpi,
            WindowsAndMessaging::{self, HICON, ICONINFO, SM_CXSMICON},
        },
    },
    core::w,
};

use quartz_core::presentation::{SelfregBadge, TaskbarTheme, TrayBase};

/// 32-bit ARGB pixel format used for top-down icon DIB sections.
const PIXEL_BITS: u16 = 32;
/// Standard 96 DPI baseline when Windows reports no per-window DPI.
const DEFAULT_DPI: u32 = 96;
/// Standard small icon width at 96 DPI when `GetSystemMetricsForDpi` returns a non-positive value.
const FALLBACK_ICON_SIDE: u32 = 16;

#[derive(Debug, snafu::Snafu)]
pub(in crate::platform::windows) enum GenerateTrayIconsError {
    #[snafu(display("could not generate tray icon pixels or handles: {source}"))]
    Windows { source: windows::core::Error },
    #[snafu(display("tray icon GDI operation failed: {operation}"))]
    Gdi { operation: GdiCall },
}

impl From<windows::core::Error> for GenerateTrayIconsError {
    fn from(source: windows::core::Error) -> Self {
        Self::Windows { source }
    }
}

/// GDI calls that report failure without a documented extended last-error value.
#[derive(Debug, Clone, Copy, PartialEq, Eq, strum::Display)]
pub(in crate::platform::windows) enum GdiCall {
    CreateDIBSection,
    CreateBitmap,
}

impl GdiCall {
    fn check(self, outcome: GdiOutcome) -> Result<(), GenerateTrayIconsError> {
        match outcome {
            GdiOutcome::Succeeded => Ok(()),
            GdiOutcome::Failed => Err(GenerateTrayIconsError::Gdi { operation: self }),
        }
    }
}

enum GdiOutcome {
    Succeeded,
    Failed,
}

impl GdiOutcome {
    fn from_success(succeeded: bool) -> Self {
        if succeeded {
            Self::Succeeded
        } else {
            Self::Failed
        }
    }
}

/// Taskbar metrics and theme that determine the rendered tray bitmap.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct TrayAppearance {
    pub(super) side: u32,
    pub(super) theme: TaskbarTheme,
}

impl TrayAppearance {
    pub(super) fn read(window: HWND) -> Self {
        Self {
            side: icon_side(window),
            theme: taskbar_theme(),
        }
    }
}

#[derive(Debug)]
struct OwnedIcon(HICON);

impl Drop for OwnedIcon {
    fn drop(&mut self) {
        // SAFETY: Only icons created by CreateIconIndirect are owned here; Shell has copied them.
        let _ = unsafe { WindowsAndMessaging::DestroyIcon(self.0) };
    }
}

struct OwnedBitmap(HBITMAP);

impl Drop for OwnedBitmap {
    fn drop(&mut self) {
        // SAFETY: This guard uniquely owns the GDI bitmap created for icon construction.
        let _ = unsafe { Gdi::DeleteObject(self.0.into()) };
    }
}

/// Lazily builds and caches native `HICON`s per `(TrayBase, SelfregBadge)` for one appearance.
#[derive(Debug)]
pub(super) struct IconCache {
    appearance: TrayAppearance,
    icons: HashMap<(TrayBase, SelfregBadge), OwnedIcon>,
}

impl IconCache {
    pub(super) fn for_window(window: HWND) -> Self {
        Self::with_appearance(TrayAppearance::read(window))
    }

    pub(super) fn with_appearance(appearance: TrayAppearance) -> Self {
        Self {
            appearance,
            icons: HashMap::new(),
        }
    }

    pub(super) fn appearance(&self) -> TrayAppearance {
        self.appearance
    }

    /// Re-reads DPI and taskbar theme; drops all cached `HICON`s if either changed.
    pub(super) fn refresh(&mut self, window: HWND) -> bool {
        self.set_appearance(TrayAppearance::read(window))
    }

    fn set_appearance(&mut self, appearance: TrayAppearance) -> bool {
        if self.appearance == appearance {
            return false;
        }
        self.icons.clear();
        self.appearance = appearance;
        true
    }

    /// Returns the cached `HICON` for `(base, badge)`, rendering and caching it on first use.
    ///
    /// # Errors
    /// Returns GDI or icon creation failures.
    pub(super) fn icon(
        &mut self,
        base: TrayBase,
        badge: SelfregBadge,
    ) -> Result<HICON, GenerateTrayIconsError> {
        if let Some(icon) = self.icons.get(&(base, badge)) {
            return Ok(icon.0);
        }
        let pixels = quartz_core::presentation::render_tray_mark(
            self.appearance.side,
            self.appearance.theme,
            base,
            badge,
        );
        let created = build_icon(self.appearance.side, &pixels)?;
        let handle = created.0;
        self.icons.insert((base, badge), created);
        Ok(handle)
    }
}

fn icon_side(window: HWND) -> u32 {
    // SAFETY: `window` is our live tray HWND; GetDpiForWindow returns 0 on failure.
    let dpi = match unsafe { HiDpi::GetDpiForWindow(window) } {
        0 => DEFAULT_DPI,
        dpi => dpi,
    };
    // SAFETY: SM_CXSMICON is a documented system metric index and `dpi` is non-zero.
    let metric = unsafe { HiDpi::GetSystemMetricsForDpi(SM_CXSMICON, dpi) };
    u32::try_from(metric)
        .ok()
        .filter(|&side| side > 0)
        .unwrap_or(FALLBACK_ICON_SIDE)
}

fn taskbar_theme() -> TaskbarTheme {
    let mut value = 0_u32;
    let mut size = u32::try_from(std::mem::size_of::<u32>()).expect("u32 size fits u32");
    // SAFETY: Both registry names are static NUL-terminated UTF-16 strings; `value` and `size`
    // point to valid writable storage matching `RRF_RT_REG_DWORD`.
    let status = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            w!(r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize"),
            w!("SystemUsesLightTheme"),
            RRF_RT_REG_DWORD,
            None,
            Some(std::ptr::from_mut(&mut value).cast()),
            Some(&mut size),
        )
    };
    if status == ERROR_SUCCESS && value == 1 {
        TaskbarTheme::Light
    } else {
        TaskbarTheme::Dark
    }
}

fn build_icon(side: u32, pixels: &[u32]) -> Result<OwnedIcon, GenerateTrayIconsError> {
    let side_i32 = i32::try_from(side).expect("tray icon side fits i32");
    let side_usize = usize::try_from(side).expect("tray icon side fits usize");
    assert_eq!(
        pixels.len(),
        side_usize * side_usize,
        "rendered pixel count must equal side * side"
    );

    let info = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: super::super::structure_size::<BITMAPINFOHEADER>(),
            biWidth: side_i32,
            biHeight: -side_i32,
            biPlanes: 1,
            biBitCount: PIXEL_BITS,
            biCompression: BI_RGB.0,
            ..Default::default()
        },
        ..Default::default()
    };
    let mut bits = std::ptr::null_mut();
    // SAFETY: `info` describes a valid top-down 32-bit DIB section; `bits` receives its pixel buffer.
    let color = OwnedBitmap(unsafe {
        Gdi::CreateDIBSection(None, &info, DIB_RGB_COLORS, &mut bits, None, 0)
    }?);
    GdiCall::CreateDIBSection.check(GdiOutcome::from_success(!bits.is_null()))?;
    // SAFETY: `CreateDIBSection` allocated `side * side` aligned `u32` pixels and `pixels` has the
    // exact same length and does not overlap the GDI buffer.
    unsafe {
        std::ptr::copy_nonoverlapping(pixels.as_ptr(), bits.cast::<u32>(), pixels.len());
    }

    // Monochrome bitmap scan lines must be 16-bit word-aligned by `CreateBitmap`.
    let mask_row_bytes = side_usize.div_ceil(16) * 2;
    let mask_bytes = vec![0_u8; mask_row_bytes * side_usize];
    // SAFETY: `mask_bytes` provides a complete word-aligned monochrome bitmap copied synchronously.
    let mask =
        unsafe { Gdi::CreateBitmap(side_i32, side_i32, 1, 1, Some(mask_bytes.as_ptr().cast())) };
    GdiCall::CreateBitmap.check(GdiOutcome::from_success(!mask.is_invalid()))?;
    let mask = OwnedBitmap(mask);

    let icon_info = ICONINFO {
        fIcon: windows::core::BOOL::from(true),
        hbmMask: mask.0,
        hbmColor: color.0,
        ..Default::default()
    };
    // SAFETY: `CreateIconIndirect` copies the live colour and mask bitmaps into a new owned icon.
    let created = unsafe { WindowsAndMessaging::CreateIconIndirect(&icon_info) }?;
    Ok(OwnedIcon(created))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn failed_gdi_calls_identify_operation_without_an_extended_error_source() {
        use std::error::Error as _;
        for operation in [GdiCall::CreateDIBSection, GdiCall::CreateBitmap] {
            let error = operation
                .check(GdiOutcome::Failed)
                .expect_err("injected GDI failure");
            assert!(error.source().is_none());
            assert!(
                matches!(error, GenerateTrayIconsError::Gdi { operation: reported } if reported == operation)
            );
            operation
                .check(GdiOutcome::Succeeded)
                .expect("injected success");
        }
    }

    #[test]
    fn icon_cache_builds_lazily_combines_base_with_badge_and_resets_on_appearance_change() {
        let mut cache = IconCache::with_appearance(TrayAppearance {
            side: 20,
            theme: TaskbarTheme::Dark,
        });
        let recording = cache
            .icon(TrayBase::Recording, SelfregBadge::None)
            .expect("recording icon");
        assert!(!recording.is_invalid());
        assert_eq!(
            cache
                .icon(TrayBase::Recording, SelfregBadge::None)
                .expect("cached recording icon"),
            recording
        );
        let privacy_review = cache
            .icon(TrayBase::Privacy, SelfregBadge::Review)
            .expect("combined privacy + review icon");
        assert!(!privacy_review.is_invalid());
        assert_ne!(privacy_review, recording);

        assert!(!cache.set_appearance(TrayAppearance {
            side: 20,
            theme: TaskbarTheme::Dark,
        }));
        assert_eq!(cache.icons.len(), 2);

        assert!(cache.set_appearance(TrayAppearance {
            side: 24,
            theme: TaskbarTheme::Light,
        }));
        assert!(cache.icons.is_empty());
        let rebuilt = cache
            .icon(TrayBase::Recording, SelfregBadge::None)
            .expect("rebuilt icon");
        assert!(!rebuilt.is_invalid());
    }
}
