//! Win32 `PrintWindow` (`PW_RENDERFULLCONTENT`) -> RGBA DIB -> PNG capture helpers
//! used by `--screenshot-tour` and automated visual verification.

use std::fs;
use std::path::Path;

use anyhow::{Context, bail};
use gpui::Window;
use image::{ImageBuffer, Rgba};

#[cfg(not(target_os = "windows"))]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PortableWindowHandle(pub usize);

/// Pixel statistics returned after encoding a captured frame.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CaptureImageStats {
    pub width: u32,
    pub height: u32,
    pub non_black_pixels: usize,
    pub non_zero_alpha_pixels: usize,
    pub alpha_upgraded: bool,
}

/// Extracts the native Win32 `HWND` backing a GPUI `Window`.
#[cfg(target_os = "windows")]
pub fn extract_window_hwnd(window: &Window) -> Option<windows::Win32::Foundation::HWND> {
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    let handle = HasWindowHandle::window_handle(window).ok()?;
    match handle.as_raw() {
        RawWindowHandle::Win32(win32) => Some(windows::Win32::Foundation::HWND(
            win32.hwnd.get() as *mut std::ffi::c_void
        )),
        _ => None,
    }
}

/// Returns the native surface handle on Linux/macOS. The field is intentionally
/// shaped like the Win32 helper so higher-level placement code can keep one
/// logical handle representation without importing platform APIs.
#[cfg(not(target_os = "windows"))]
pub fn extract_window_hwnd(window: &Window) -> Option<PortableWindowHandle> {
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    let handle = HasWindowHandle::window_handle(window).ok()?;
    let raw = match handle.as_raw() {
        RawWindowHandle::Xlib(handle) => handle.window as usize,
        RawWindowHandle::Xcb(handle) => handle.window.get() as usize,
        RawWindowHandle::Wayland(handle) => handle.surface.as_ptr() as usize,
        RawWindowHandle::AppKit(handle) => handle.ns_view.as_ptr() as usize,
        RawWindowHandle::UiKit(handle) => handle.ui_view.as_ptr() as usize,
        _ => return None,
    };
    (raw != 0).then_some(PortableWindowHandle(raw))
}

/// GPU readback excludes the native frame, so check the HWND as well as the image.
#[cfg(all(windows, feature = "visual-tests"))]
pub fn ensure_frameless_popup(window: &Window) -> anyhow::Result<gpui::Size<gpui::DevicePixels>> {
    use windows::Win32::{Foundation::RECT, UI::WindowsAndMessaging::*};
    let hwnd = extract_window_hwnd(window).context("popup HWND")?;
    let (mut outer, mut client) = (RECT::default(), RECT::default());
    let style = unsafe {
        GetWindowRect(hwnd, &mut outer)?;
        GetClientRect(hwnd, &mut client)?;
        GetWindowLongPtrW(hwnd, GWL_STYLE) as u32
    };
    let width = outer.right - outer.left;
    let height = outer.bottom - outer.top;
    anyhow::ensure!(
        style & WS_POPUP.0 != 0
            && style & (WS_CAPTION | WS_THICKFRAME).0 == 0
            && width == client.right
            && height == client.bottom
            && width > 0
            && height > 0,
        "expected a frameless popup, style={style:#010x}, outer={width}x{height}, client={}x{}",
        client.right, client.bottom
    );
    Ok(gpui::size(gpui::DevicePixels(width), gpui::DevicePixels(height)))
}

/// Presents a probe-owned window outside the desktop without activating it. Motion
/// policy sees a presented window; the user's foreground window and pointer stay put.
#[cfg(all(windows, feature = "visual-tests"))]
pub fn present_motion_fixture(window: &Window, width: f32, height: f32) -> anyhow::Result<()> {
    use windows::Win32::{Foundation::RECT, UI::WindowsAndMessaging::*};
    let hwnd = extract_window_hwnd(window).context("motion fixture HWND")?;
    unsafe {
        let style = GetWindowLongPtrW(hwnd, GWL_EXSTYLE);
        SetWindowLongPtrW(hwnd, GWL_EXSTYLE, style | WS_EX_NOACTIVATE.0 as isize | WS_EX_TOOLWINDOW.0 as isize);
        // Show without activation before sizing. SW_SHOWNOACTIVATE may restore the
        // normal placement; the following SetWindowPos keeps both size and position exact.
        SetWindowPos(hwnd, None, -24000, -24000, 0, 0, SWP_NOACTIVATE | SWP_NOZORDER | SWP_NOSIZE)?;
        if !IsWindowVisible(hwnd).as_bool() { let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE); }
        let (mut outer, mut client) = (RECT::default(), RECT::default());
        GetWindowRect(hwnd,&mut outer)?; GetClientRect(hwnd,&mut client)?;
        let dpi=window.scale_factor();
        SetWindowPos(hwnd,None,-24000,-24000,
            (width*dpi).round() as i32 + outer.right-outer.left-client.right+client.left,
            (height*dpi).round() as i32 + outer.bottom-outer.top-client.bottom+client.top,
            SWP_NOACTIVATE | SWP_NOZORDER)?;
    }
    Ok(())
}

/// Converts a top-down 32bpp BGRA DIB byte slice into RGBA bytes, normalizing
/// all-zero alpha channels (`RGBX` surfaces) into opaque alpha `255`.
pub fn bgra_to_rgba_pixels(bgra: &[u8]) -> (Vec<u8>, bool) {
    let mut rgba = Vec::with_capacity(bgra.len());
    let mut any_alpha_nonzero = false;
    for px in bgra.chunks_exact(4) {
        let b = px[0];
        let g = px[1];
        let r = px[2];
        let a = px[3];
        if a > 0 {
            any_alpha_nonzero = true;
        }
        rgba.push(r);
        rgba.push(g);
        rgba.push(b);
        rgba.push(a);
    }

    let mut alpha_upgraded = false;
    if !any_alpha_nonzero {
        let has_rgb = rgba
            .chunks_exact(4)
            .any(|px| px[0] != 0 || px[1] != 0 || px[2] != 0);
        if has_rgb {
            for px in rgba.chunks_exact_mut(4) {
                px[3] = 255;
            }
            alpha_upgraded = true;
        }
    }

    (rgba, alpha_upgraded)
}

/// Summarizes decoded RGBA pixel luma/alpha coverage and rejects completely blank captures.
pub fn validate_non_blank_rgba(
    rgba: &[u8],
    width: u32,
    height: u32,
    alpha_upgraded: bool,
) -> anyhow::Result<CaptureImageStats> {
    let expected_len = (width as usize)
        .checked_mul(height as usize)
        .and_then(|n| n.checked_mul(4))
        .context("capture image dimensions overflow")?;
    if width == 0 || height == 0 || rgba.len() != expected_len {
        bail!(
            "invalid captured RGBA buffer ({}x{}, {} bytes)",
            width,
            height,
            rgba.len()
        );
    }

    let mut non_black_pixels = 0usize;
    let mut non_zero_alpha_pixels = 0usize;
    for px in rgba.chunks_exact(4) {
        if px[0] > 0 || px[1] > 0 || px[2] > 0 {
            non_black_pixels += 1;
        }
        if px[3] > 0 {
            non_zero_alpha_pixels += 1;
        }
    }

    if non_black_pixels == 0 {
        bail!("captured frame ({width}x{height}) rendered completely black/empty pixels");
    }

    Ok(CaptureImageStats {
        width,
        height,
        non_black_pixels,
        non_zero_alpha_pixels,
        alpha_upgraded,
    })
}

/// Captures a raw Win32 `HWND` (`isize`) to `out_path` cleanly without holding any UI context borrow.
#[cfg(target_os = "windows")]
pub fn capture_hwnd_raw_to_png(
    hwnd_raw: isize,
    out_path: &Path,
) -> anyhow::Result<CaptureImageStats> {
    capture_hwnd_to_png(
        windows::Win32::Foundation::HWND(hwnd_raw as *mut std::ffi::c_void),
        out_path,
    )
}

#[cfg(not(target_os = "windows"))]
pub fn capture_hwnd_raw_to_png(
    _hwnd_raw: isize,
    _out_path: &Path,
) -> anyhow::Result<CaptureImageStats> {
    bail!("HWND screenshot capture is only implemented on Windows");
}

/// Captures `hwnd` to `out_path` as a 32-bit RGBA PNG using Win32 `PrintWindow`
/// (`PW_RENDERFULLCONTENT`) with `BitBlt` fallback.
#[cfg(target_os = "windows")]
pub fn capture_hwnd_to_png(
    hwnd: windows::Win32::Foundation::HWND,
    out_path: &Path,
) -> anyhow::Result<CaptureImageStats> {
    capture_window_pixels(hwnd, out_path, false)
}

/// Lossless client-area capture for paired renderer tests. Both targets use this
/// same path; a failed PrintWindow call is an error, never an implicit screen copy.
#[cfg(target_os = "windows")]
pub fn capture_client_to_png(
    hwnd: windows::Win32::Foundation::HWND,
    out_path: &Path,
) -> anyhow::Result<CaptureImageStats> {
    capture_window_pixels(hwnd, out_path, true)
}

#[cfg(target_os = "windows")]
fn capture_window_pixels(
    hwnd: windows::Win32::Foundation::HWND,
    out_path: &Path,
    client_only: bool,
) -> anyhow::Result<CaptureImageStats> {
    use std::ffi::c_void;
    use std::mem::size_of;
    use windows::Win32::Foundation::{HWND, RECT};
    use windows::Win32::Graphics::Gdi::{
        BI_RGB, BITMAPINFO, BITMAPINFOHEADER, BitBlt, CAPTUREBLT, CreateCompatibleDC,
        CreateDIBSection, DIB_RGB_COLORS, DeleteDC, DeleteObject, GdiFlush, GetDC, GetWindowDC,
        HDC, HGDIOBJ, ReleaseDC, SRCCOPY, SelectObject,
    };
    use windows::Win32::UI::WindowsAndMessaging::{
        GetClientRect, GetWindowRect, IsIconic, IsWindowVisible,
    };

    const PW_RENDERFULLCONTENT: u32 = 2;

    #[link(name = "user32")]
    unsafe extern "system" {
        fn PrintWindow(hwnd: *mut c_void, hdc_blt: *mut c_void, n_flags: u32) -> i32;
    }

    struct DcGuard(HDC, Option<HWND>);
    impl Drop for DcGuard {
        fn drop(&mut self) {
            if !self.0.is_invalid() {
                unsafe {
                    if let Some(target) = self.1 {
                        let _ = ReleaseDC(Some(target), self.0);
                    } else if self.0.0.is_null() {
                        // unreachable guard
                    } else {
                        let _ = DeleteDC(self.0);
                    }
                }
            }
        }
    }

    struct ScreenDcGuard(HDC);
    impl Drop for ScreenDcGuard {
        fn drop(&mut self) {
            if !self.0.is_invalid() {
                unsafe {
                    let _ = ReleaseDC(None, self.0);
                }
            }
        }
    }

    struct BitmapGuard(windows::Win32::Graphics::Gdi::HBITMAP);
    impl Drop for BitmapGuard {
        fn drop(&mut self) {
            if !self.0.is_invalid() {
                unsafe {
                    let _ = DeleteObject(HGDIOBJ(self.0.0));
                }
            }
        }
    }

    if hwnd.is_invalid() {
        bail!("cannot capture invalid HWND");
    }
    if client_only
        && (unsafe { IsIconic(hwnd).as_bool() } || !unsafe { IsWindowVisible(hwnd).as_bool() })
    {
        bail!("strict client capture requires a visible, non-minimized window");
    }

    let mut rect = RECT::default();
    if client_only {
        unsafe { GetClientRect(hwnd, &mut rect) }.context("GetClientRect failed")?;
    } else {
        unsafe { GetWindowRect(hwnd, &mut rect) }.context("GetWindowRect failed")?;
    }
    let width = rect.right - rect.left;
    let height = rect.bottom - rect.top;
    if width <= 0 || height <= 0 {
        bail!("window has non-positive bounds: {width}x{height}");
    }

    let screen_dc = ScreenDcGuard(unsafe { GetDC(None) });
    if screen_dc.0.is_invalid() {
        bail!("GetDC(None) returned null");
    }
    let mem_dc = DcGuard(unsafe { CreateCompatibleDC(Some(screen_dc.0)) }, None);
    if mem_dc.0.is_invalid() {
        bail!("CreateCompatibleDC failed");
    }

    let bmi = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: width,
            biHeight: -height, // top-down DIB
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB.0,
            ..Default::default()
        },
        ..Default::default()
    };

    let mut bits_ptr: *mut c_void = std::ptr::null_mut();
    let bitmap = BitmapGuard(
        unsafe {
            CreateDIBSection(
                Some(screen_dc.0),
                &bmi,
                DIB_RGB_COLORS,
                &mut bits_ptr,
                None,
                0,
            )
        }
        .context("CreateDIBSection failed")?,
    );
    if bits_ptr.is_null() {
        bail!("CreateDIBSection returned null pixel pointer");
    }

    let prev_obj = unsafe { SelectObject(mem_dc.0, HGDIOBJ(bitmap.0.0)) };

    let printed = unsafe {
        PrintWindow(
            hwnd.0,
            mem_dc.0.0,
            PW_RENDERFULLCONTENT | u32::from(client_only),
        )
    };
    let byte_len = (width as usize) * (height as usize) * 4;

    if printed == 0 && client_only {
        unsafe {
            let _ = SelectObject(mem_dc.0, prev_obj);
        }
        bail!("PrintWindow client capture failed; no fallback was used");
    }
    if printed == 0 {
        let win_dc = DcGuard(unsafe { GetWindowDC(Some(hwnd)) }, Some(hwnd));
        if !win_dc.0.is_invalid() {
            unsafe {
                BitBlt(
                    mem_dc.0,
                    0,
                    0,
                    width,
                    height,
                    Some(win_dc.0),
                    0,
                    0,
                    SRCCOPY | CAPTUREBLT,
                )
            }
            .context("BitBlt fallback failed")?;
        }
    }

    unsafe {
        let _ = GdiFlush();
    }

    let bgra = unsafe { std::slice::from_raw_parts(bits_ptr as *const u8, byte_len) };
    let (mut rgba, mut alpha_upgraded) = bgra_to_rgba_pixels(bgra);

    // If PrintWindow returned an all-black buffer (e.g. compositor still initializing),
    // try one BitBlt pass directly from the window surface.
    let mut non_black = rgba
        .chunks_exact(4)
        .filter(|px| px[0] > 0 || px[1] > 0 || px[2] > 0)
        .count();
    if non_black == 0 && printed != 0 && !client_only {
        let win_dc = DcGuard(unsafe { GetWindowDC(Some(hwnd)) }, Some(hwnd));
        if !win_dc.0.is_invalid()
            && unsafe {
                BitBlt(
                    mem_dc.0,
                    0,
                    0,
                    width,
                    height,
                    Some(win_dc.0),
                    0,
                    0,
                    SRCCOPY | CAPTUREBLT,
                )
            }
            .is_ok()
        {
            unsafe {
                let _ = GdiFlush();
            }
            let retry_bgra = unsafe { std::slice::from_raw_parts(bits_ptr as *const u8, byte_len) };
            (rgba, alpha_upgraded) = bgra_to_rgba_pixels(retry_bgra);
            non_black = rgba
                .chunks_exact(4)
                .filter(|px| px[0] > 0 || px[1] > 0 || px[2] > 0)
                .count();
        }
    }

    unsafe {
        let _ = SelectObject(mem_dc.0, prev_obj);
    }

    let _ = non_black;
    let stats = validate_non_blank_rgba(&rgba, width as u32, height as u32, alpha_upgraded)?;

    if let Some(parent) = out_path.parent() {
        fs::create_dir_all(parent).context("failed to create screenshot output dir")?;
    }
    let img: ImageBuffer<Rgba<u8>, Vec<u8>> =
        ImageBuffer::from_raw(width as u32, height as u32, rgba)
            .context("failed to construct RGBA ImageBuffer")?;
    img.save(out_path)
        .with_context(|| format!("failed to write PNG to {}", out_path.display()))?;

    Ok(stats)
}

#[cfg(not(target_os = "windows"))]
pub fn capture_hwnd_to_png(_hwnd: (), _out_path: &Path) -> anyhow::Result<CaptureImageStats> {
    bail!("HWND screenshot capture is only implemented on Windows");
}
