//! 只开一个。又双击了一次图标时，把已经在运行的那个叫出来，它可能缩在托盘里。

use std::{
    hash::{DefaultHasher, Hash, Hasher},
    path::PathBuf,
    sync::atomic::{AtomicBool, AtomicIsize, Ordering},
};

use windows::{
    core::{w, HSTRING, PCWSTR, PWSTR},
    Win32::{
        Foundation::{CloseHandle, GetLastError, ERROR_ALREADY_EXISTS, HANDLE, HWND},
        Globalization::GetUserDefaultUILanguage,
        System::Threading::{
            CreateEventW, OpenProcess, QueryFullProcessImageNameW, SetEvent, WaitForSingleObject, INFINITE, PROCESS_NAME_WIN32,
            PROCESS_QUERY_LIMITED_INFORMATION,
        },
        UI::WindowsAndMessaging::{
            AllowSetForegroundWindow, FindWindowExW, GetClassNameW, GetWindowThreadProcessId, MessageBoxW, ASFW_ANY, MB_ICONINFORMATION, MB_SETFOREGROUND,
        },
    },
};

/// 有人敲它，就是又启动了一次
static BELL: AtomicIsize = AtomicIsize::new(0);
static LEAVING: AtomicBool = AtomicBool::new(false);

/// 是不是第一个。不是的话已经通知了前一个，自己该退出了。
pub fn first() -> bool {
    // 名字是以前叫 Contact 时定的，不能换，否则新旧两版会同时开着。页面数据另外存放的算另一份，互不相干
    let mut place = DefaultHasher::new();
    std::env::var_os("WEBVIEW2_USER_DATA_FOLDER").hash(&mut place);
    let name = HSTRING::from(format!("Local\\app.contact.voice-{:016x}", place.finish()));
    unsafe {
        // 前一个是用管理员身份开的，敲不到它，那就照常启动
        let Ok(bell) = CreateEventW(None, false, false, &name) else { return true };
        if GetLastError() == ERROR_ALREADY_EXISTS {
            // 刚下载了新版，旧版却还在托盘里：只把旧的叫出来的话，会以为已经换好了
            if let Some(old) = other_version() {
                // 提示框可能会一直开着。不放手的话，旧版退出后再打开新版，还会以为有另一个在运行
                let _ = CloseHandle(bell);
                // 页面还没打开，不知道软件里选的语言，按系统的来。低 10 位是语种，4 是中文
                let text = if GetUserDefaultUILanguage() & 0x3ff == 4 {
                    format!(
                        "这个软件的另一个版本还开着：\n{}\n\n先退出它：在屏幕右下角的托盘图标上点右键，选“退出”。然后再打开这一个。",
                        old.display()
                    )
                } else {
                    format!(
                        "Another version of this app is still running:\n{}\n\nQuit it first: right-click its tray icon at the bottom right of the screen and choose Quit. Then open this one again.",
                        old.display()
                    )
                };
                MessageBoxW(None, &HSTRING::from(text), w!("PixelTalkie"), MB_ICONINFORMATION | MB_SETFOREGROUND);
                return false;
            }
            // 只有刚被用户点开的程序能把窗口放到最前面，把这个资格让给它
            let _ = AllowSetForegroundWindow(ASFW_ANY);
            let _ = SetEvent(bell);
            return false;
        }
        BELL.store(bell.0 as isize, Ordering::Release);
    }
    true
}

/// 窗口标题。0.9.5 及以前叫 Contact，也要认得
const TITLES: [PCWSTR; 2] = [w!("PixelTalkie"), w!("Contact")];

/// 正开着的那个和自己不是同一个程序时，返回它的位置
fn other_version() -> Option<PathBuf> {
    let me = std::env::current_exe().ok()?;
    let mine = std::fs::read(&me).ok()?;
    let ours = |p: &PathBuf| {
        let name = p.file_stem().unwrap_or_default().to_string_lossy().to_lowercase();
        name.contains("pixeltalkie") || name.contains("contact")
    };
    let mut found = None;
    for title in TITLES {
        let mut window = None;
        while let Ok(next) = unsafe { FindWindowExW(None, window, None, title) } {
            window = Some(next);
            // 上面那个提示框也叫这个名字，不是软件的窗口
            let mut class = [0u16; 16];
            let n = unsafe { GetClassNameW(next, &mut class) } as usize;
            if class[..n] == "#32770".encode_utf16().collect::<Vec<_>>() {
                continue;
            }
            let Some(path) = program_of(next).filter(ours) else { continue };
            if path == me || std::fs::read(&path).is_ok_and(|b| b == mine) {
                return None;
            }
            found = Some(path);
        }
    }
    found
}

fn program_of(window: HWND) -> Option<PathBuf> {
    let (mut pid, mut path, mut len) = (0, [0u16; 1024], 1024);
    unsafe {
        GetWindowThreadProcessId(window, Some(&mut pid));
        let process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
        let r = QueryFullProcessImageNameW(process, PROCESS_NAME_WIN32, PWSTR(path.as_mut_ptr()), &mut len);
        let _ = CloseHandle(process);
        r.ok()?;
    }
    Some(PathBuf::from(String::from_utf16_lossy(&path[..len as usize])))
}

pub fn watch(show: impl Fn() + Send + 'static) {
    let bell = BELL.load(Ordering::Acquire);
    if bell == 0 {
        return;
    }
    std::thread::spawn(move || unsafe {
        let bell = HANDLE(bell as *mut _);
        while WaitForSingleObject(bell, INFINITE).0 == 0 && !LEAVING.load(Ordering::Acquire) {
            show();
        }
        let _ = CloseHandle(bell);
    });
}

/// 开始退出：之后再双击图标，就该新开一个，而不是来叫这个马上要消失的。
pub fn release() {
    let bell = BELL.swap(0, Ordering::AcqRel);
    if bell != 0 {
        LEAVING.store(true, Ordering::Release);
        let _ = unsafe { SetEvent(HANDLE(bell as *mut _)) };
    }
}
