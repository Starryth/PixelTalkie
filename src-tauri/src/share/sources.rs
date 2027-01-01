//! 列出可以共享的显示器和窗口，并给每个生成一张小预览图。

use base64::{engine::general_purpose::STANDARD, Engine};
use serde::Serialize;
use windows::{
    core::BOOL,
    Win32::{
        Foundation::{HWND, LPARAM, RECT},
        Graphics::{
            Dwm::{DwmGetWindowAttribute, DWMWA_CLOAKED, DWMWA_EXTENDED_FRAME_BOUNDS},
            Gdi::*,
        },
        Storage::Xps::{PrintWindow, PRINT_WINDOW_FLAGS},
        UI::WindowsAndMessaging::*,
    },
};

const THUMB: (i32, i32) = (320, 180);
/// 让 PrintWindow 也能画出由显卡渲染的窗口
const RENDER_FULL_CONTENT: PRINT_WINDOW_FLAGS = PRINT_WINDOW_FLAGS(2);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Target {
    Monitor(isize),
    Window(isize),
}

impl Target {
    pub fn parse(id: &str) -> Option<Target> {
        let (kind, handle) = id.split_once(':')?;
        let handle = handle.parse().ok()?;
        match kind {
            "monitor" => Some(Target::Monitor(handle)),
            "window" => Some(Target::Window(handle)),
            _ => None,
        }
    }

    /// 画面所在的显示器，用来挑选最合适的显卡。
    pub fn monitor(self) -> HMONITOR {
        match self {
            Target::Monitor(h) => HMONITOR(h as *mut _),
            Target::Window(h) => unsafe { MonitorFromWindow(HWND(h as *mut _), MONITOR_DEFAULTTONEAREST) },
        }
    }

    /// 窗口已经被关掉了。
    pub fn gone(self) -> bool {
        matches!(self, Target::Window(h) if !unsafe { IsWindow(Some(HWND(h as *mut _))) }.as_bool())
    }

    /// 窗口所属的程序。应用商店里的程序，外面那层窗口是系统代开的，要看里面那层是谁的，不然录不到它的声音。
    pub fn process(self) -> Option<u32> {
        let Target::Window(h) = self else { return None };
        let h = HWND(h as *mut _);
        let mut class = [0u16; 64];
        let n = unsafe { GetClassNameW(h, &mut class) } as usize;
        let (outer, mut inner) = (process_of(h), 0u32);
        if String::from_utf16_lossy(&class[..n]) == "ApplicationFrameWindow" {
            let mut found = (outer, &mut inner);
            unsafe {
                let _ = EnumChildWindows(Some(h), Some(on_child), LPARAM(&mut found as *mut _ as isize));
            }
        }
        [inner, outer].into_iter().find(|pid| *pid != 0)
    }
}

fn process_of(h: HWND) -> u32 {
    let mut pid = 0;
    unsafe { GetWindowThreadProcessId(h, Some(&mut pid)) };
    pid
}

/// 找到第一个属于别的程序的下级窗口就停。
unsafe extern "system" fn on_child(h: HWND, p: LPARAM) -> BOOL {
    let (outer, inner) = &mut *(p.0 as *mut (u32, &mut u32));
    let pid = process_of(h);
    if pid != 0 && pid != *outer {
        **inner = pid;
    }
    (**inner == 0).into()
}

#[derive(Serialize)]
pub struct Source {
    pub id: String,
    pub kind: &'static str,
    pub title: String,
    pub width: i32,
    pub height: i32,
    pub thumb: Option<String>,
}

pub fn list() -> Vec<Source> {
    let mut out = Vec::new();
    unsafe {
        let mut monitors: Vec<HMONITOR> = Vec::new();
        let _ = EnumDisplayMonitors(None, None, Some(on_monitor), LPARAM(&mut monitors as *mut _ as isize));
        let mut list: Vec<(bool, RECT, HMONITOR)> = monitors
            .into_iter()
            .filter_map(|m| {
                let mut i = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
                GetMonitorInfoW(m, &mut i).as_bool().then_some((i.dwFlags & 1 != 0, i.rcMonitor, m))
            })
            .collect();
        list.sort_by_key(|(primary, r, _)| (!primary, r.left));
        for (n, (primary, r, m)) in list.iter().enumerate() {
            let (width, height) = (r.right - r.left, r.bottom - r.top);
            out.push(Source {
                id: format!("monitor:{}", m.0 as isize),
                kind: "monitor",
                title: format!("屏幕 {}{}", n + 1, if *primary { "（主屏）" } else { "" }),
                width,
                height,
                thumb: thumbnail(width, height, |dc, w, h| {
                    let screen = GetDC(None);
                    SetStretchBltMode(dc, HALFTONE);
                    let ok = StretchBlt(dc, 0, 0, w, h, Some(screen), r.left, r.top, width, height, SRCCOPY).as_bool();
                    ReleaseDC(None, screen);
                    ok
                }),
            });
        }

        let mut windows: Vec<HWND> = Vec::new();
        let _ = EnumWindows(Some(on_window), LPARAM(&mut windows as *mut _ as isize));
        for h in windows {
            if let Some(s) = window_source(h) {
                out.push(s);
            }
        }
    }
    out
}

unsafe extern "system" fn on_monitor(m: HMONITOR, _: HDC, _: *mut RECT, p: LPARAM) -> BOOL {
    (*(p.0 as *mut Vec<HMONITOR>)).push(m);
    true.into()
}

unsafe extern "system" fn on_window(h: HWND, p: LPARAM) -> BOOL {
    (*(p.0 as *mut Vec<HWND>)).push(h);
    true.into()
}

unsafe fn window_source(h: HWND) -> Option<Source> {
    if !IsWindowVisible(h).as_bool() || IsIconic(h).as_bool() || IsHungAppWindow(h).as_bool() {
        return None;
    }
    if GetWindowLongW(h, GWL_EXSTYLE) as u32 & WS_EX_TOOLWINDOW.0 != 0 {
        return None;
    }
    let mut cloaked = 0u32;
    let _ = DwmGetWindowAttribute(h, DWMWA_CLOAKED, &mut cloaked as *mut _ as *mut _, 4);
    if cloaked != 0 || process_of(h) == std::process::id() {
        return None;
    }
    let mut buf = [0u16; 256];
    let n = GetWindowTextW(h, &mut buf) as usize;
    let title = String::from_utf16_lossy(&buf[..n]).trim().to_string();
    if title.is_empty() || title == "Program Manager" {
        return None;
    }
    let mut r = RECT::default();
    if DwmGetWindowAttribute(h, DWMWA_EXTENDED_FRAME_BOUNDS, &mut r as *mut _ as *mut _, size_of::<RECT>() as u32).is_err() {
        GetWindowRect(h, &mut r).ok()?;
    }
    let (width, height) = (r.right - r.left, r.bottom - r.top);
    if width < 120 || height < 80 {
        return None;
    }
    Some(Source {
        id: format!("window:{}", h.0 as isize),
        kind: "window",
        title,
        width,
        height,
        thumb: thumbnail(width, height, |dc, w, ht| {
            // PrintWindow 只能按原尺寸画，先画到一张大图再缩小
            let full = CreateCompatibleDC(Some(dc));
            let screen = GetDC(None);
            let bmp = CreateCompatibleBitmap(screen, width, height);
            ReleaseDC(None, screen);
            let old = SelectObject(full, bmp.into());
            let ok = PrintWindow(h, full, RENDER_FULL_CONTENT).as_bool();
            SetStretchBltMode(dc, HALFTONE);
            let ok = ok && StretchBlt(dc, 0, 0, w, ht, Some(full), 0, 0, width, height, SRCCOPY).as_bool();
            SelectObject(full, old);
            let _ = DeleteObject(bmp.into());
            let _ = DeleteDC(full);
            ok
        }),
    })
}

/// 按比例缩到预览大小，返回 JPEG 的 data URL。
unsafe fn thumbnail(width: i32, height: i32, draw: impl FnOnce(HDC, i32, i32) -> bool) -> Option<String> {
    if width <= 0 || height <= 0 {
        return None;
    }
    let scale = (THUMB.0 as f32 / width as f32).min(THUMB.1 as f32 / height as f32).min(1.0);
    let (w, h) = (((width as f32 * scale) as i32).max(1), ((height as f32 * scale) as i32).max(1));
    let dc = CreateCompatibleDC(None);
    let info = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: w,
            biHeight: -h,
            biPlanes: 1,
            biBitCount: 32,
            ..Default::default()
        },
        ..Default::default()
    };
    let mut bits = std::ptr::null_mut();
    let result = CreateDIBSection(Some(dc), &info, DIB_RGB_COLORS, &mut bits, None, 0).ok().and_then(|bmp| {
        let old = SelectObject(dc, bmp.into());
        let ok = draw(dc, w, h);
        let _ = GdiFlush();
        let jpeg = ok.then(|| {
            let pixels = std::slice::from_raw_parts(bits as *const u8, (w * h * 4) as usize);
            let mut out = Vec::new();
            jpeg_encoder::Encoder::new(&mut out, 70)
                .encode(pixels, w as u16, h as u16, jpeg_encoder::ColorType::Bgra)
                .ok()
                .map(|_| format!("data:image/jpeg;base64,{}", STANDARD.encode(&out)))
        });
        SelectObject(dc, old);
        let _ = DeleteObject(bmp.into());
        jpeg.flatten()
    });
    let _ = DeleteDC(dc);
    result
}

#[cfg(test)]
mod tests {
    use super::Target;

    #[test]
    fn parses_ids() {
        assert_eq!(Target::parse("monitor:65537"), Some(Target::Monitor(65537)));
        assert_eq!(Target::parse("window:-3"), Some(Target::Window(-3)));
        assert_eq!(Target::parse("file:1"), None);
        assert_eq!(Target::parse("window:abc"), None);
    }
}
