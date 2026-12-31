//! 托盘图标：关窗口后软件缩到这里，人还在房间里。

use std::sync::Mutex;

use serde::Deserialize;
use tauri::{
    image::Image,
    menu::{CheckMenuItem, Menu, MenuItem, PredefinedMenuItem},
    tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent},
    AppHandle, Emitter, Manager, WebviewWindow, Wry,
};
use windows::Win32::UI::WindowsAndMessaging::{GetSystemMetrics, SM_CXSMICON};

const ID: &str = "main";

/// 点关闭时怎么办
#[derive(Clone, Copy, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum OnClose {
    /// 还没选过，让页面问一次
    Ask,
    Tray,
    Quit,
}

/// 页面随时告诉这里的状态
#[derive(Deserialize)]
pub struct Status {
    tip: String,
    /// 在房间里
    room: bool,
    muted: bool,
    /// 菜单上的字，按软件里选的语言：打开、静音、离开、退出
    labels: [String; 4],
}

struct Tray {
    open: MenuItem<Wry>,
    quit: MenuItem<Wry>,
    mute: CheckMenuItem<Wry>,
    leave: MenuItem<Wry>,
    on_close: Mutex<OnClose>,
    tip: Mutex<String>,
}

pub fn create(app: &AppHandle) -> tauri::Result<()> {
    let open = MenuItem::with_id(app, "open", "打开 PixelTalkie", true, None::<&str>)?;
    let mute = CheckMenuItem::with_id(app, "mute", "静音", false, false, None::<&str>)?;
    let leave = MenuItem::with_id(app, "leave", "离开房间", false, None::<&str>)?;
    let quit = MenuItem::with_id(app, "quit", "退出", true, None::<&str>)?;
    let line = || PredefinedMenuItem::separator(app);
    let menu = Menu::with_items(app, &[&open, &line()?, &mute, &leave, &line()?, &quit])?;
    TrayIconBuilder::with_id(ID)
        .icon(picture(false))
        .tooltip("PixelTalkie")
        .menu(&menu)
        .show_menu_on_left_click(false)
        .on_menu_event(|app, e| match e.id().as_ref() {
            "open" => show(app),
            "quit" => crate::quit(app),
            // 静音和离开由页面来做，和点界面上的按钮一样
            other => {
                let _ = app.emit_to("main", "tray", other);
            }
        })
        .on_tray_icon_event(|icon, e| {
            if let TrayIconEvent::Click { button: MouseButton::Left, button_state: MouseButtonState::Up, .. } = e {
                show(icon.app_handle());
            }
        })
        .build(app)?;
    // 页面还没准备好时点关闭，就直接退出
    app.manage(Tray { open, quit, mute, leave, on_close: Mutex::new(OnClose::Quit), tip: Mutex::new("PixelTalkie".into()) });
    Ok(())
}

/// 图标是 16×16 格画的，按系统要的大小逐格放大，不会发虚。静音时和头像一样戴上口罩。
fn picture(muted: bool) -> Image<'static> {
    let source = tauri::include_image!("icons/32x32.png");
    let size = (unsafe { GetSystemMetrics(SM_CXSMICON) } as u32).clamp(16, 64);
    let within = |x: u32, y: u32, (left, top, width, height): (u32, u32, u32, u32)| (left..left + width).contains(&x) && (top..top + height).contains(&y);
    let mut rgba = Vec::with_capacity((size * size * 4) as usize);
    for i in 0..size * size {
        let (x, y) = (i % size * 16 / size, i / size * 16 / size);
        let at = ((y * 2 * 32 + x * 2) * 4) as usize;
        let mut dot = [source.rgba()[at], source.rgba()[at + 1], source.rgba()[at + 2], source.rgba()[at + 3]];
        if muted && (within(x, y, (5, 10, 6, 3)) || within(x, y, (4, 10, 8, 1))) {
            dot = if within(x, y, (6, 11, 4, 1)) { [0xb4, 0xc2, 0xae, 255] } else { [0xee, 0xf3, 0xe6, 255] };
        }
        rgba.extend(dot);
    }
    Image::new_owned(rgba, size, size)
}

/// 图标此刻真的在托盘里。资源管理器没在运行时加不上去，这时把窗口藏起来就再也找不到了。
fn there(app: &AppHandle, tray: &Tray) -> bool {
    let tip = tray.tip.lock().unwrap().clone();
    app.tray_by_id(ID).is_some_and(|icon| icon.set_tooltip(Some(tip)).is_ok())
}

pub fn show(app: &AppHandle) {
    let Some(main) = app.get_webview_window("main") else { return };
    let _ = main.show();
    if main.is_minimized().unwrap_or(false) {
        let _ = main.unminimize();
    }
    let _ = main.set_focus();
}

/// 用户要关主窗口
pub fn closing(main: &WebviewWindow) {
    let app = main.app_handle();
    let choice = app.try_state::<Tray>().filter(|t| there(app, t)).map(|t| *t.on_close.lock().unwrap());
    match choice {
        Some(OnClose::Tray) => {
            let _ = main.hide();
        }
        Some(OnClose::Ask) => {
            // 窗口可能正最小化着，从任务栏上点的关闭
            show(app);
            let _ = main.emit_to("main", "close-asked", ());
        }
        Some(OnClose::Quit) | None => crate::quit(app),
    }
}

#[tauri::command]
pub fn set_on_close(app: AppHandle, choice: OnClose) {
    if let Some(tray) = app.try_state::<Tray>() {
        *tray.on_close.lock().unwrap() = choice;
    }
}

#[tauri::command]
pub fn set_tray(app: AppHandle, status: Status) {
    let Some(tray) = app.try_state::<Tray>() else { return };
    let [open, mute, leave, quit] = &status.labels;
    let _ = tray.open.set_text(open);
    let _ = tray.mute.set_text(mute);
    let _ = tray.leave.set_text(leave);
    let _ = tray.quit.set_text(quit);
    let _ = tray.mute.set_enabled(status.room);
    let _ = tray.mute.set_checked(status.muted);
    let _ = tray.leave.set_enabled(status.room);
    if let Some(icon) = app.tray_by_id(ID) {
        let _ = icon.set_icon(Some(picture(status.muted)));
        let _ = icon.set_tooltip(Some(&status.tip));
    }
    *tray.tip.lock().unwrap() = status.tip;
}
