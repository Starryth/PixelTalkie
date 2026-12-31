//! 让 WebView2 加载器并进 exe，不用再带一个 WebView2Loader.dll。
//! 微软给了静态版（见 build.rs），但它是用微软的编译器编的，要用到那边运行库里的几样东西。
//! 我们的工具链没有这些，在这里补上。名字和用法都是微软定的，不能改。

use std::{
    ffi::c_void,
    hash::{BuildHasher, RandomState},
    sync::{
        atomic::{AtomicI32, AtomicUsize, Ordering::SeqCst},
        Condvar, Mutex, PoisonError,
    },
};

extern "C" {
    fn malloc(size: usize) -> *mut c_void;
    fn free(p: *mut c_void);
}

/// 申请内存，失败时返回空
#[export_name = "??2@YAPEAX_KAEBUnothrow_t@std@@@Z"]
unsafe extern "C" fn new(size: usize, _: *const c_void) -> *mut c_void {
    malloc(size.max(1))
}

/// 申请内存，调用它的地方不检查失败，所以失败只能退出
#[export_name = "??_U@YAPEAX_K@Z"]
unsafe extern "C" fn new_array(size: usize) -> *mut c_void {
    let p = malloc(size.max(1));
    if p.is_null() {
        std::process::abort();
    }
    p
}

#[export_name = "??3@YAXPEAX_K@Z"]
unsafe extern "C" fn delete(p: *mut c_void, _: usize) {
    free(p);
}

#[export_name = "??_V@YAXPEAX@Z"]
unsafe extern "C" fn delete_array(p: *mut c_void) {
    free(p);
}

#[export_name = "?nothrow@std@@3Unothrow_t@1@B"]
static NOTHROW: u8 = 0;

/// 函数进出时用它核对栈有没有被写坏。每次运行换一个数，见 start
#[export_name = "__security_cookie"]
static COOKIE: AtomicUsize = AtomicUsize::new(0x2B99_2DDF_A232);

/// 只有核对不上才会走到这里，这时不能再往下运行
#[export_name = "__security_check_cookie"]
unsafe extern "C" fn check_cookie(found: usize) {
    if found != COOKIE.load(SeqCst) {
        std::process::abort();
    }
}

/// C++ 里函数内的静态变量只初始化一次，下面三样管这件事。
/// 每个变量旁边有一个标记：0 还没开始，-1 正在初始化，其他是已经好了。标记比 EPOCH 大时，才会来问 begin。
#[export_name = "_Init_thread_epoch"]
#[link_section = ".tls$"]
static EPOCH: AtomicI32 = AtomicI32::new(i32::MIN);
static LOCK: Mutex<()> = Mutex::new(());
static DONE: Condvar = Condvar::new();

/// 返回后标记是 -1，就由调用者来初始化
#[export_name = "_Init_thread_header"]
unsafe extern "C" fn begin(mark: &AtomicI32) {
    let mut lock = LOCK.lock().unwrap_or_else(PoisonError::into_inner);
    while mark.load(SeqCst) == -1 {
        lock = DONE.wait(lock).unwrap_or_else(PoisonError::into_inner);
    }
    let _ = mark.compare_exchange(0, -1, SeqCst, SeqCst);
}

#[export_name = "_Init_thread_footer"]
unsafe extern "C" fn finish(mark: &AtomicI32) {
    let _lock = LOCK.lock().unwrap_or_else(PoisonError::into_inner);
    mark.store(1, SeqCst);
    DONE.notify_all();
}

/// 要最先调用：加载器的函数正在运行时不能换。
pub fn start() {
    // 最高两个字节按规定是 0
    COOKIE.store((RandomState::new().hash_one(std::process::id()) >> 16) as usize | 1, SeqCst);
}
