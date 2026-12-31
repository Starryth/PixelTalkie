//! 游戏占满处理器时，让抓屏、录音和发送的线程先运行，别人看到的画面才不会卡。
//! 用的是 Windows 专门管多媒体线程的服务（MMCSS）：不需要管理员权限，
//! 用得太多时系统会自己把它们降下来，总给别的程序留一份。

use std::sync::Once;

use windows::{
    core::{w, PCWSTR},
    Win32::{
        Foundation::HANDLE,
        System::Threading::{
            AvRevertMmThreadCharacteristics, AvSetMmThreadCharacteristicsW, GetCurrentThread, GetThreadPriority, SetThreadPriority,
            THREAD_PRIORITY, THREAD_PRIORITY_HIGHEST,
        },
    },
};

/// 系统自带的任务名。这两种不会因为窗口不在最前面就降级，而共享时最前面的正是游戏
pub const VIDEO: PCWSTR = w!("Capture");
/// 比画面再高一级：声音断一下比少一帧明显，而且几乎不占时间
pub const SOUND: PCWSTR = w!("Audio");

/// 提高当前线程的优先级，丢弃时还原。里面的句柄不能跨线程，所以只能在同一个线程里丢弃。
pub enum Raised {
    Mmcss(HANDLE),
    /// 服务不可用时只提高普通的优先级，记下原来的
    Plain(i32),
}

impl Raised {
    pub fn new(task: PCWSTR) -> Raised {
        unsafe {
            match AvSetMmThreadCharacteristicsW(task, &mut 0) {
                Ok(h) => Raised::Mmcss(h),
                Err(e) => {
                    static ONCE: Once = Once::new();
                    ONCE.call_once(|| log::warn!("多媒体调度服务不可用，改用普通的高优先级：{e}"));
                    let old = GetThreadPriority(GetCurrentThread());
                    let _ = SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_HIGHEST);
                    Raised::Plain(old)
                }
            }
        }
    }
}

impl Drop for Raised {
    fn drop(&mut self) {
        let _ = match self {
            Raised::Mmcss(h) => unsafe { AvRevertMmThreadCharacteristics(*h) },
            Raised::Plain(old) => unsafe { SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY(*old)) },
        };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn raises_and_restores() {
        let now = || unsafe { GetThreadPriority(GetCurrentThread()) };
        let before = now();
        // 最后一个名字系统里没有，走的是服务不可用时的那条路
        for task in [VIDEO, SOUND, w!("PixelTalkie no such task")] {
            let raised = Raised::new(task);
            assert!(now() > before);
            drop(raised);
            assert_eq!(now(), before);
        }
    }
}
