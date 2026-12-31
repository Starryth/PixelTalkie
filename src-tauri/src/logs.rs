//! 日志放在哪里、怎么导出。写日志的部分在 pixeltalkie_core::journal，和服务端共用。

use std::{fs, path::PathBuf, sync::Mutex};

use pixeltalkie_core::journal;
use tauri::{AppHandle, Manager, State};
use windows::{
    core::{w, PCWSTR},
    Win32::System::Registry::{RegGetValueW, HKEY_LOCAL_MACHINE, RRF_RT_REG_SZ},
};

/// 刚导出的那一份。只能在资源管理器里显示它，不能被用来打开别的东西
#[derive(Default)]
pub struct Exported(Mutex<Option<PathBuf>>);

/// 页面数据另外存放的算另一份软件（见 single.rs），它的日志也跟着放在那边
fn apart() -> Option<PathBuf> {
    std::env::var_os("WEBVIEW2_USER_DATA_FOLDER").map(PathBuf::from)
}

pub fn start() {
    // 和 tauri.conf.json 里的 identifier 一致。它是以前叫 Contact 时定的，设置也存在这里，换了大家的设置就没了
    let dir = apart().or_else(|| Some(PathBuf::from(std::env::var_os("LOCALAPPDATA")?).join("app.contact.voice")));
    journal::start(dir.unwrap_or_else(std::env::temp_dir).join("logs").join("pixeltalkie.log"));
    log::info!("启动 {}", about());
}

/// 软件和系统的版本，查问题时最先要看的
fn about() -> String {
    let web = tauri::webview_version().unwrap_or_else(|_| "没有找到".into());
    format!("PixelTalkie {}（{}），Windows {}，网页组件 {web}", env!("CARGO_PKG_VERSION"), std::env::consts::ARCH, build())
}

/// 系统的内部版本号，例如 26300
fn build() -> String {
    let mut text = [0u16; 32];
    let mut size = size_of_val(&text) as u32;
    let key = w!(r"SOFTWARE\Microsoft\Windows NT\CurrentVersion");
    let r = unsafe {
        RegGetValueW(HKEY_LOCAL_MACHINE, key, w!("CurrentBuildNumber"), RRF_RT_REG_SZ, None, Some(text.as_mut_ptr() as *mut _), Some(&mut size))
    };
    if r.is_err() {
        return "版本未知".into();
    }
    unsafe { PCWSTR(text.as_ptr()).to_string() }.unwrap_or_default()
}

/// 页面里发生的事也记到同一个文件里
#[tauri::command]
pub fn write_log(level: String, text: String) {
    match level.as_str() {
        "error" => log::error!(target: "pixeltalkie::page", "{text}"),
        "warn" => log::warn!(target: "pixeltalkie::page", "{text}"),
        _ => log::info!(target: "pixeltalkie::page", "{text}"),
    }
}

/// 合成一个文件放进“下载”文件夹，返回它的位置。
#[tauri::command]
pub fn export_log(app: AppHandle, exported: State<Exported>) -> Result<String, String> {
    let dir = apart().or_else(|| app.path().download_dir().ok()).or_else(|| app.path().desktop_dir().ok()).ok_or("找不到“下载”文件夹")?;
    let file = dir.join(format!("pixeltalkie-log-{}.txt", journal::stamp()));
    // 带上 BOM，旧版记事本才认得出是 UTF-8
    fs::write(&file, format!("\u{feff}{}\n\n{}", about(), journal::read()).replace('\n', "\r\n")).map_err(|e| format!("日志保存失败：{e}"))?;
    let shown = file.display().to_string();
    *exported.0.lock().unwrap() = Some(file);
    Ok(shown)
}

/// 在资源管理器里指给用户看。
#[tauri::command]
pub fn show_log(exported: State<Exported>) {
    use std::os::windows::process::CommandExt;
    if let Some(file) = exported.0.lock().unwrap().as_ref() {
        // 资源管理器自己解析这个参数，引号要照它的规矩放
        let _ = std::process::Command::new("explorer.exe").raw_arg(format!("/select,\"{}\"", file.display())).spawn();
    }
}

/// 网页组件自己崩溃时，页面没机会说话，由这里记下来。
pub fn watch_page(window: &tauri::WebviewWindow) {
    use webview2_com::{Microsoft::Web::WebView2::Win32::COREWEBVIEW2_PROCESS_FAILED_KIND, ProcessFailedEventHandler};
    let _ = window.with_webview(|w| {
        let told = ProcessFailedEventHandler::create(Box::new(|_, e| {
            let mut kind = COREWEBVIEW2_PROCESS_FAILED_KIND::default();
            if let Some(e) = e {
                unsafe { e.ProcessFailedKind(&mut kind)? };
            }
            // 0 主进程，1 页面，2 页面没有响应，6 显卡，其余见 WebView2 文档
            log::error!("网页组件的进程出了问题，类型 {}", kind.0);
            Ok(())
        }));
        let mut token = 0;
        let _ = unsafe { w.controller().CoreWebView2().and_then(|v| v.add_ProcessFailed(&told, &mut token)) };
    });
}
