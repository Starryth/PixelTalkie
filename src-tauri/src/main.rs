#![windows_subsystem = "windows"]

mod discovery;
mod hotkey;
#[cfg(target_env = "gnu")]
mod loader;
mod logs;
mod share;
mod single;
mod tray;
mod tunnel;

use std::{
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

use serde::Serialize;
use tauri::{
    webview::{PermissionKind, PermissionResponse},
    AppHandle, Emitter, Manager, State, WebviewUrl, WebviewWindowBuilder,
};

use pixeltalkie_core::{room, web};
use discovery::{Finder, FoundRoom, LocalAddress};
use share::{sources, Share};

#[derive(Default)]
struct App {
    host: Mutex<Option<room::Host>>,
    share: Mutex<Option<Arc<Share>>>,
    finder: Arc<Finder>,
    /// 开着的悬浮窗。开、关、挪都要等上一次做完，否则连着点几下会留下一个关不掉的
    overlay: tokio::sync::Mutex<Option<Overlay>>,
}

struct Overlay {
    corner: String,
    /// 所在屏幕的左上角
    screen: (i32, i32),
}

#[derive(Serialize)]
struct Hosted {
    port: u16,
    addresses: Vec<LocalAddress>,
    /// 能否用浏览器加入
    web: bool,
}

#[tauri::command]
async fn create_room(handle: AppHandle, app: State<'_, App>, setup: room::Setup) -> Result<Hosted, String> {
    app.host.lock().unwrap().take();
    let addresses = discovery::local_addresses();
    let tls = handle
        .path()
        .app_local_data_dir()
        .map_err(|e| e.to_string())
        .and_then(|dir| web::certificate(&dir, addresses.iter().map(|a| a.ip.clone()).collect()))
        .inspect_err(|e| log::warn!("网页版不可用：{e}"))
        .ok();
    let secure = tls.is_some();
    let resolver = handle.asset_resolver();
    let assets: web::Assets = Arc::new(move |path| resolver.get(path.to_string()).map(|a| (a.bytes.into(), a.mime_type)));
    let host = room::start(setup, assets, tls.map(|c| c.acceptor), None).await?;
    let port = host.port;
    tokio::spawn(discovery::announce(host.room.clone(), port, host.closed()));
    *app.host.lock().unwrap() = Some(host);
    Ok(Hosted { port, addresses, web: secure })
}

#[tauri::command]
fn close_room(app: State<App>) {
    app.host.lock().unwrap().take();
}

/// 连接自建服务器：先建好加密通道，再让页面从本机端口进去。
#[tauri::command]
async fn open_tunnel(host: String, port: u16) -> Result<tunnel::Tunnel, String> {
    tunnel::open(&host, port).await
}

#[tauri::command]
fn found_rooms(app: State<App>) -> Vec<FoundRoom> {
    app.finder.list()
}

#[tauri::command]
fn local_addresses() -> Vec<LocalAddress> {
    discovery::local_addresses()
}

#[tauri::command]
async fn list_sources() -> Result<Vec<sources::Source>, String> {
    tokio::task::spawn_blocking(sources::list).await.map_err(|e| e.to_string())
}

/// 语音是网页组件的主进程（及其下级）播放的。系统不把它算作本程序的下级进程，所以要单独问出它的编号。
async fn sound_process(handle: &AppHandle) -> Option<u32> {
    let (tx, rx) = tokio::sync::oneshot::channel();
    handle
        .get_webview_window("main")?
        .with_webview(move |w| {
            let mut pid = 0;
            let ok = unsafe { w.controller().CoreWebView2().and_then(|v| v.BrowserProcessId(&mut pid)) };
            let _ = tx.send(ok.ok().map(|_| pid));
        })
        .ok()?;
    rx.await.ok()?
}

#[tauri::command]
async fn start_share(handle: AppHandle, app: State<'_, App>, source: String, options: share::Options) -> Result<share::Info, String> {
    let target = sources::Target::parse(&source).ok_or("所选的画面无效")?;
    app.share.lock().unwrap().take();
    let own_sound = sound_process(&handle).await.ok_or("无法区分本软件的声音，请重启软件再试")?;
    let h = handle.clone();
    let share = tokio::task::spawn_blocking(move || {
        Share::start(target, options, own_sound, move |reason| {
            let _ = h.emit("share-ended", reason);
        })
    })
    .await
    .map_err(|e| e.to_string())??;
    let info = share.info.clone();
    let share = Arc::new(share);
    let weak = Arc::downgrade(&share);
    *app.share.lock().unwrap() = Some(share);
    tokio::spawn(async move {
        let mut last = Instant::now();
        loop {
            tokio::time::sleep(Duration::from_secs(1)).await;
            let Some(s) = weak.upgrade().filter(|s| s.running()) else { return };
            let _ = handle.emit("share-stats", s.stats(last.elapsed()));
            last = Instant::now();
        }
    });
    Ok(info)
}

#[tauri::command]
fn stop_share(app: State<App>) {
    app.share.lock().unwrap().take();
}

#[tauri::command]
async fn share_accept(app: State<'_, App>, viewer: u32, offer: String) -> Result<String, String> {
    let share = app.share.lock().unwrap().clone().ok_or("现在没有共享")?;
    share.accept(viewer, &offer).await
}

#[tauri::command]
fn share_drop(app: State<App>, viewer: u32) {
    if let Some(s) = app.share.lock().unwrap().as_ref() {
        s.drop_viewer(viewer);
    }
}

/// 画面由服务器分发时，它会告诉我们有几个人在看、最慢的那位网速多少、有没有人的线路正堵着（旧版服务器不说这个）。
#[tauri::command]
fn share_audience(app: State<App>, viewers: usize, kbps: u32, slow: Option<bool>) {
    if let Some(s) = app.share.lock().unwrap().as_ref() {
        s.audience(viewers, kbps, slow.unwrap_or(false));
    }
}

#[tauri::command]
fn set_hotkeys(keys: hotkey::Keys) {
    hotkey::set(keys);
}

const OVERLAY_SIZE: (f64, f64) = (240.0, 300.0);
const OVERLAY_MARGIN: f64 = 12.0;

/// 打开、移动或关闭游戏内悬浮窗。corner 形如 left-top；None 表示关闭。
#[tauri::command]
async fn set_overlay(handle: AppHandle, corner: Option<String>) -> Result<(), String> {
    let app = handle.state::<App>();
    let mut open = app.overlay.lock().await;
    let before = open.take();
    if let Some(old) = handle.get_webview_window("overlay") {
        old.destroy().map_err(|e| e.to_string())?;
        // 等旧窗口真正消失，才能用同一个名字再开
        for _ in 0..50 {
            if handle.get_webview_window("overlay").is_none() {
                break;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    }
    let Some(corner) = corner else { return Ok(()) };
    if !["left-top", "right-top", "left-bottom", "right-bottom"].contains(&corner.as_str()) {
        return Err("悬浮窗位置无效".into());
    }
    let screens = handle.available_monitors().unwrap_or_default();
    // 有全屏的游戏就放在它那个屏幕，没有就留在原来的屏幕，一开始放在主屏
    let find = |at: (i32, i32)| screens.iter().find(|m| (m.position().x, m.position().y) == at).cloned();
    let monitor = fullscreen_at()
        .and_then(find)
        .or_else(|| before.and_then(|o| find(o.screen)))
        .or_else(|| handle.primary_monitor().ok().flatten())
        .or_else(|| screens.first().cloned())
        .ok_or("找不到显示器")?;
    let scale = monitor.scale_factor();
    let (at, size) = (monitor.position().to_logical::<f64>(scale), monitor.size().to_logical::<f64>(scale));
    let x = if corner.starts_with("left") { OVERLAY_MARGIN } else { size.width - OVERLAY_SIZE.0 - OVERLAY_MARGIN };
    let y = if corner.ends_with("top") { OVERLAY_MARGIN } else { size.height - OVERLAY_SIZE.1 - OVERLAY_MARGIN };
    let window = WebviewWindowBuilder::new(&handle, "overlay", WebviewUrl::App(format!("index.html#overlay={corner}").into()))
        .title("PixelTalkie 悬浮窗")
        .inner_size(OVERLAY_SIZE.0, OVERLAY_SIZE.1)
        .position(at.x + x, at.y + y)
        .decorations(false)
        .transparent(true)
        .shadow(false)
        .resizable(false)
        .skip_taskbar(true)
        .always_on_top(true)
        // 不抢焦点，否则一打开就会把游戏切到后台
        .focused(false)
        .focusable(false)
        // 不让它出现在共享画面里
        .content_protected(true)
        // 同一份数据目录的窗口必须用相同的参数
        .additional_browser_args(BROWSER_ARGS)
        .build()
        .map_err(|e| e.to_string())?;
    *open = Some(Overlay { corner, screen: (monitor.position().x, monitor.position().y) });
    window.set_ignore_cursor_events(true).map_err(|e| e.to_string())
}

/// 最前面的是铺满整个屏幕的别的程序（多半是游戏）时，返回那个屏幕的左上角。
fn fullscreen_at() -> Option<(i32, i32)> {
    use windows::Win32::{
        Foundation::RECT,
        Graphics::Gdi::{GetMonitorInfoW, MonitorFromWindow, MONITORINFO, MONITOR_DEFAULTTONEAREST},
        UI::WindowsAndMessaging::{GetClassNameW, GetForegroundWindow, GetWindowRect, GetWindowThreadProcessId},
    };
    unsafe {
        let front = GetForegroundWindow();
        let (mut pid, mut class, mut r) = (0, [0u16; 32], RECT::default());
        GetWindowThreadProcessId(front, Some(&mut pid));
        let n = GetClassNameW(front, &mut class) as usize;
        let class = String::from_utf16_lossy(&class[..n]);
        // 点一下桌面，最前面的就是它，也是铺满的
        if pid == 0 || pid == std::process::id() || ["Progman", "WorkerW"].contains(&class.as_str()) {
            return None;
        }
        GetWindowRect(front, &mut r).ok()?;
        let mut info = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
        let m = GetMonitorInfoW(MonitorFromWindow(front, MONITOR_DEFAULTTONEAREST), &mut info).as_bool().then_some(info.rcMonitor)?;
        (r.left <= m.left && r.top <= m.top && r.right >= m.right && r.bottom >= m.bottom).then_some((m.left, m.top))
    }
}

/// 游戏换到了别的屏幕，悬浮窗跟过去。
fn follow_game(handle: &AppHandle) {
    let app = handle.state::<App>();
    // 正在开或者关，下次再看
    let Ok(open) = app.overlay.try_lock() else { return };
    let Some(corner) = open.as_ref().filter(|o| fullscreen_at().is_some_and(|at| at != o.screen)).map(|o| o.corner.clone()) else { return };
    drop(open);
    let handle = handle.clone();
    tauri::async_runtime::spawn(async move {
        if let Err(e) = set_overlay(handle, Some(corner)).await {
            log::warn!("悬浮窗没能换到游戏所在的屏幕：{e}");
        }
    });
}

/// 用默认浏览器打开聊天里的链接。只放行网址，避免被用来启动程序。
#[tauri::command]
fn open_link(url: String) -> Result<(), String> {
    use windows::{
        core::{w, HSTRING, PCWSTR},
        Win32::UI::{Shell::ShellExecuteW, WindowsAndMessaging::SW_SHOWNORMAL},
    };
    let lower = url.to_ascii_lowercase();
    if !(lower.starts_with("https://") || lower.starts_with("http://")) || url.chars().any(|c| c.is_control() || c.is_whitespace() || c == '"') {
        return Err("只能打开网址".into());
    }
    let r = unsafe { ShellExecuteW(None, w!("open"), &HSTRING::from(url), PCWSTR::null(), PCWSTR::null(), SW_SHOWNORMAL) };
    (r.0 as isize > 32).then_some(()).ok_or_else(|| "打不开这个网址".into())
}

/// 让系统不要因为窗口被游戏挡住就降低本软件的计时精度和速度，否则声音和画面会卡顿。
fn stay_responsive() {
    use windows::Win32::System::Threading::{
        GetCurrentProcess, ProcessPowerThrottling, SetProcessInformation, PROCESS_POWER_THROTTLING_CURRENT_VERSION,
        PROCESS_POWER_THROTTLING_EXECUTION_SPEED, PROCESS_POWER_THROTTLING_IGNORE_TIMER_RESOLUTION, PROCESS_POWER_THROTTLING_STATE,
    };
    let state = PROCESS_POWER_THROTTLING_STATE {
        Version: PROCESS_POWER_THROTTLING_CURRENT_VERSION,
        ControlMask: PROCESS_POWER_THROTTLING_EXECUTION_SPEED | PROCESS_POWER_THROTTLING_IGNORE_TIMER_RESOLUTION,
        StateMask: 0,
    };
    unsafe {
        let _ = SetProcessInformation(
            GetCurrentProcess(),
            ProcessPowerThrottling,
            &state as *const _ as *const _,
            size_of::<PROCESS_POWER_THROTTLING_STATE>() as u32,
        );
    }
}

/// 主窗口是不是一点也看不见：缩到托盘或最小化了，或者被最前面的窗口（通常是全屏游戏）整个盖住。
fn covered(main: windows::Win32::Foundation::HWND) -> bool {
    use windows::Win32::{
        Foundation::RECT,
        Graphics::Dwm::{DwmGetWindowAttribute, DWMWA_EXTENDED_FRAME_BOUNDS},
        UI::WindowsAndMessaging::{GetForegroundWindow, GetWindowLongW, IsIconic, IsWindowVisible, GWL_EXSTYLE, WS_EX_LAYERED, WS_EX_TRANSPARENT},
    };
    let bounds = |w| {
        let mut r = RECT::default();
        unsafe { DwmGetWindowAttribute(w, DWMWA_EXTENDED_FRAME_BOUNDS, &mut r as *mut _ as *mut _, size_of::<RECT>() as u32) }.ok().map(|_| r)
    };
    unsafe {
        if IsIconic(main).as_bool() || !IsWindowVisible(main).as_bool() {
            return true;
        }
        let front = GetForegroundWindow();
        // 截图工具之类的窗口虽然铺满屏幕，却是透明的
        if front.is_invalid() || front == main || GetWindowLongW(front, GWL_EXSTYLE) as u32 & (WS_EX_LAYERED | WS_EX_TRANSPARENT).0 != 0 {
            return false;
        }
        match (bounds(main), bounds(front)) {
            (Some(m), Some(f)) => f.left <= m.left && f.top <= m.top && f.right >= m.right && f.bottom >= m.bottom,
            _ => false,
        }
    }
}

/// 让网页组件归还暂时用不着的内存。页面照常运行，语音不受影响。
fn save_memory(window: &tauri::WebviewWindow, on: bool) {
    use webview2_com::Microsoft::Web::WebView2::Win32::{
        ICoreWebView2_19, COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_LOW, COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_NORMAL,
    };
    use windows::core::Interface;
    let _ = window.with_webview(move |w| {
        let level = if on { COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_LOW } else { COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_NORMAL };
        // 旧版网页组件没有这个接口，那就算了
        let _ = unsafe { w.controller().CoreWebView2().and_then(|v| v.cast::<ICoreWebView2_19>()).and_then(|v| v.SetMemoryUsageTargetLevel(level)) };
    });
}

/// 看不见的时候告诉页面别再更新画面，把显卡、CPU 和内存让给游戏。
fn watch_cover(window: tauri::WebviewWindow) {
    let Ok(main) = window.hwnd().map(|h| h.0 as isize) else { return };
    std::thread::spawn(move || {
        let mut told = false;
        // 刚启动时窗口要等页面准备好才出现，那不算藏起来
        while !window.is_visible().unwrap_or(true) {
            std::thread::sleep(Duration::from_millis(100));
        }
        loop {
            std::thread::sleep(Duration::from_millis(400));
            follow_game(window.app_handle());
            let now = covered(windows::Win32::Foundation::HWND(main as *mut _));
            if now != told {
                told = now;
                let _ = window.emit_to("main", "covered", now);
                save_memory(&window, now);
            }
        }
    });
}

/// 前三项是 Tauri 默认就关掉的浏览器功能；WebRtcHideLocalIpsWithMdns 会把本机地址藏起来，
/// 虚拟局域网里解析不了那种地址，直连会失败。disable-lcd-text 去掉点阵字边上的彩色毛边，其余几项让窗口在后台时语音不受影响。
/// no-proxy-server：代理软件的绕过名单里没有虚拟局域网的地址，不关掉的话连接会被送进代理，进不了朋友的房间。
/// disable-accelerated-video-encode：画面由我们自己编码，用不着浏览器来。不关掉的话，第一次建立语音连接时它要清点显卡的
/// 编码器，整个界面会冻住将近一秒。解码不受影响。
const BROWSER_ARGS: &str = "--no-proxy-server --disable-accelerated-video-encode --disable-features=msWebOOUI,msPdfOOUI,msSmartScreenProtection,WebRtcHideLocalIpsWithMdns \
    --autoplay-policy=no-user-gesture-required --disable-background-timer-throttling \
    --disable-renderer-backgrounding --disable-backgrounding-occluded-windows --disable-lcd-text";

/// 退出前，留给页面发出告别消息的时间
const FAREWELL: Duration = Duration::from_millis(300);

/// 整个退出，不能只剩一个悬浮窗。先藏起来，留一点时间让页面和大家告别
fn quit(app: &AppHandle) {
    single::release();
    if let Some(main) = app.get_webview_window("main") {
        let _ = main.hide();
    }
    let _ = app.emit_to("main", "app-closing", ());
    let app = app.clone();
    std::thread::spawn(move || {
        std::thread::sleep(FAREWELL);
        app.exit(0);
    });
}

fn main() {
    #[cfg(target_env = "gnu")]
    loader::start();
    if !single::first() {
        return;
    }
    logs::start();
    stay_responsive();
    tauri::Builder::default()
        .manage(App::default())
        .manage(logs::Exported::default())
        .setup(|app| {
            WebviewWindowBuilder::new(app, "main", WebviewUrl::default())
                .title("PixelTalkie")
                .inner_size(1120.0, 720.0)
                .min_inner_size(760.0, 520.0)
                .center()
                // 标题栏由页面自己画
                .decorations(false)
                // 页面准备好了再出现，免得启动时先闪一下底色
                .visible(false)
                .on_page_load(|window, page| {
                    if page.event() == tauri::webview::PageLoadEvent::Finished {
                        let _ = window.show();
                    }
                })
                .additional_browser_args(BROWSER_ARGS)
                // 不关掉的话，拖进来的文件由它接走，页面收不到，没法把图片拖进聊天
                .disable_drag_drop_handler()
                .on_permission_request(|_, kind| match kind {
                    PermissionKind::Microphone => PermissionResponse::Allow,
                    _ => PermissionResponse::Default,
                })
                .build()?;
            tauri::async_runtime::spawn(app.state::<App>().finder.clone().listen());
            // 没有托盘也能用，只是关窗口就等于退出
            let _ = tray::create(app.handle());
            let handle = app.handle().clone();
            single::watch(move || tray::show(&handle));
            let window = app.get_webview_window("main").expect("main window");
            logs::watch_page(&window);
            watch_cover(window.clone());
            let main = window.clone();
            window.on_window_event(move |e| {
                if let tauri::WindowEvent::CloseRequested { api, .. } = e {
                    api.prevent_close();
                    tray::closing(&main);
                }
            });
            hotkey::watch(app.handle().clone());
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            create_room,
            close_room,
            open_tunnel,
            found_rooms,
            local_addresses,
            list_sources,
            start_share,
            stop_share,
            share_accept,
            share_drop,
            share_audience,
            set_hotkeys,
            open_link,
            logs::write_log,
            logs::export_log,
            logs::show_log,
            set_overlay,
            tray::set_on_close,
            tray::set_tray
        ])
        .build(tauri::generate_context!())
        .expect("启动失败")
        .run(|app, event| {
            if let tauri::RunEvent::Exit = event {
                log::info!("退出");
                // 直接关窗口也要通知其他人，让他们马上选出新房主
                if app.state::<App>().host.lock().unwrap().take().is_some() {
                    std::thread::sleep(Duration::from_millis(250));
                }
            }
        });
}
