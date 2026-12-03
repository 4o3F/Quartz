//! Shell icon extraction, confined to the lazy icon worker.
use std::{io, mem, path::Path};
use windows::{
    Win32::{
        Foundation::SIZE,
        Graphics::Gdi::{
            self, BI_RGB, BITMAP, BITMAPINFO, BITMAPINFOHEADER, DIB_RGB_COLORS, HBITMAP,
        },
        System::Com::{self, COINIT_MULTITHREADED},
        UI::Shell::{
            IShellItemImageFactory, SHCreateItemFromParsingName, SIIGBF_ICONONLY,
            SIIGBF_INCACHEONLY,
        },
    },
    core::PCWSTR,
};
struct Apartment;
impl Drop for Apartment {
    fn drop(&mut self) {
        // SAFETY: Created only after successful COM initialization on this worker.
        unsafe { Com::CoUninitialize() };
    }
}
struct Bitmap(HBITMAP);
impl Drop for Bitmap {
    fn drop(&mut self) {
        // SAFETY: The shell transfers ownership of this bitmap; it is never selected into a DC.
        let _ = unsafe { Gdi::DeleteObject(self.0.into()) };
    }
}
pub(crate) fn extract(exe: Option<&Path>, aumid: Option<&str>) -> Option<Vec<u8>> {
    // SAFETY: This dedicated worker owns all COM interfaces and balances initialization locally.
    unsafe { Com::CoInitializeEx(None, COINIT_MULTITHREADED) }
        .ok()
        .ok()?;
    let _apartment = Apartment;
    if let Some(id) = aumid {
        let name: Vec<u16> = format!("shell:AppsFolder\\{id}")
            .encode_utf16()
            .chain(Some(0))
            .collect();
        if let Some(png) = shell_image(&name, true) {
            return Some(png);
        }
    }
    use std::os::windows::ffi::OsStrExt as _;
    let path: Vec<u16> = exe?.as_os_str().encode_wide().chain(Some(0)).collect();
    shell_image(&path, false)
}
fn shell_image(name: &[u16], cached_only: bool) -> Option<Vec<u8>> {
    // SAFETY: The parsing name is terminated and the returned interface remains on this thread.
    let factory: IShellItemImageFactory =
        unsafe { SHCreateItemFromParsingName(PCWSTR(name.as_ptr()), None) }.ok()?;
    let flags = if cached_only {
        SIIGBF_ICONONLY | SIIGBF_INCACHEONLY
    } else {
        SIIGBF_ICONONLY
    };
    // SAFETY: Valid shell interface, fixed output size, and owned bitmap guarded below.
    let bitmap = Bitmap(unsafe { factory.GetImage(SIZE { cx: 32, cy: 32 }, flags) }.ok()?);
    let mut object = BITMAP::default();
    // SAFETY: object points to a writable BITMAP of exactly the advertised size.
    if unsafe {
        Gdi::GetObjectW(
            bitmap.0.into(),
            mem::size_of::<BITMAP>() as i32,
            Some((&mut object as *mut BITMAP).cast()),
        )
    } == 0
    {
        return None;
    }
    let width = u32::try_from(object.bmWidth).ok()?;
    let height = u32::try_from(object.bmHeight).ok()?;
    if width == 0 || width > 32 || height == 0 || height > 32 {
        return None;
    }
    let mut info = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: mem::size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: object.bmWidth,
            biHeight: -object.bmHeight,
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB.0,
            ..Default::default()
        },
        ..Default::default()
    };
    let mut pixels = vec![0_u8; (width * height * 4) as usize];
    // SAFETY: A screen DC is released below; bitmap is not selected and buffer fits all scanlines.
    let dc = unsafe { Gdi::GetDC(None) };
    if dc.is_invalid() {
        return None;
    }
    // SAFETY: Header describes the allocated top-down BGRA buffer and valid owned bitmap.
    let lines = unsafe {
        Gdi::GetDIBits(
            dc,
            bitmap.0,
            0,
            height,
            Some(pixels.as_mut_ptr().cast()),
            &mut info,
            DIB_RGB_COLORS,
        )
    };
    // SAFETY: Balances GetDC(None) on this thread.
    unsafe { Gdi::ReleaseDC(None, dc) };
    if lines != height as i32 {
        return None;
    }
    // Shell bitmaps use premultiplied BGRA; PNG stores straight RGBA.
    for pixel in pixels.as_chunks_mut::<4>().0 {
        pixel.swap(0, 2);
        let alpha = u32::from(pixel[3]);
        for channel in &mut pixel[..3] {
            *channel = (u32::from(*channel) * 255 + alpha / 2)
                .checked_div(alpha)
                .unwrap_or(0)
                .min(255) as u8;
        }
    }
    encode_rgba(width, height, &pixels).ok()
}

fn encode_rgba(width: u32, height: u32, rgba: &[u8]) -> io::Result<Vec<u8>> {
    let mut bytes = Vec::new();
    {
        let mut encoder = png::Encoder::new(&mut bytes, width, height);
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Eight);
        let mut writer = encoder.write_header().map_err(io::Error::other)?;
        writer.write_image_data(rgba).map_err(io::Error::other)?;
    }
    Ok(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn app_icon_extracts_executable_without_a_window() {
        let executable = std::env::current_exe().expect("test executable");
        let bytes = std::thread::spawn(move || extract(Some(&executable), None))
            .join()
            .expect("icon worker")
            .expect("shell executable icon");
        let mut reader = png::Decoder::new(std::io::Cursor::new(bytes))
            .read_info()
            .expect("PNG header");
        assert_eq!(reader.info().color_type, png::ColorType::Rgba);
        assert_eq!((reader.info().width, reader.info().height), (32, 32));
        let mut pixels = vec![0; reader.output_buffer_size().expect("bitmap size")];
        reader.next_frame(&mut pixels).expect("PNG pixels");
        assert!(
            pixels.as_chunks::<4>().0.iter().any(|pixel| pixel[3] != 0),
            "icon has visible pixels"
        );
    }
}
