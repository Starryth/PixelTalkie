//! 抓取显示器或单个窗口的画面（Windows Graphics Capture），画面留在显存里。

use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc,
};

use windows::{
    core::{factory, Interface},
    Foundation::{TimeSpan, TypedEventHandler},
    Graphics::{
        Capture::{Direct3D11CaptureFrame, Direct3D11CaptureFramePool, GraphicsCaptureItem, GraphicsCaptureSession},
        DirectX::{Direct3D11::IDirect3DDevice, DirectXPixelFormat},
        SizeInt32,
    },
    Win32::{
        Foundation::HWND,
        Graphics::{Direct3D11::ID3D11Texture2D, Dxgi::IDXGIDevice, Gdi::HMONITOR},
        System::WinRT::{
            Direct3D11::{CreateDirect3D11DeviceFromDXGIDevice, IDirect3DDxgiInterfaceAccess},
            Graphics::Capture::IGraphicsCaptureItemInterop,
        },
    },
};

use super::{
    gpu::{err, Gpu},
    sources::Target,
};

const BUFFERS: i32 = 3;

pub struct Capture {
    pool: Direct3D11CaptureFramePool,
    session: GraphicsCaptureSession,
    size: SizeInt32,
    closed: Arc<AtomicBool>,
    target: Target,
    /// 必须留着，否则收不到关闭通知
    _item: GraphicsCaptureItem,
}

/// 一帧画面。用完后缓冲会自动还给系统。
pub struct Frame {
    frame: Direct3D11CaptureFrame,
    pub texture: ID3D11Texture2D,
    pub size: (u32, u32),
}

impl Drop for Frame {
    fn drop(&mut self) {
        let _ = self.frame.Close();
    }
}

fn dims(s: SizeInt32) -> (u32, u32) {
    (s.Width.max(2) as u32, s.Height.max(2) as u32)
}

impl Capture {
    /// 必须在取画面的线程里调用：每来一张新画面就叫醒这个线程一次。
    pub fn new(gpu: &Gpu, target: Target) -> Result<Capture, String> {
        let interop = factory::<GraphicsCaptureItem, IGraphicsCaptureItemInterop>().map_err(|e| err("系统不支持屏幕捕获", e))?;
        let item: GraphicsCaptureItem = unsafe {
            match target {
                Target::Monitor(h) => interop.CreateForMonitor(HMONITOR(h as *mut _)),
                Target::Window(h) => interop.CreateForWindow(HWND(h as *mut _)),
            }
        }
        .map_err(|e| err("无法捕获所选的画面", e))?;
        let dxgi: IDXGIDevice = gpu.device.cast().map_err(|e| err("屏幕捕获", e))?;
        let device: IDirect3DDevice =
            unsafe { CreateDirect3D11DeviceFromDXGIDevice(&dxgi) }.and_then(|d| d.cast()).map_err(|e| err("屏幕捕获", e))?;
        let size = item.Size().map_err(|e| err("屏幕捕获", e))?;

        let closed = Arc::new(AtomicBool::new(false));
        let flag = closed.clone();
        let _ = item.Closed(&TypedEventHandler::new(move |_, _| {
            flag.store(true, Ordering::Relaxed);
            Ok(())
        }));

        let pool = Direct3D11CaptureFramePool::CreateFreeThreaded(&device, DirectXPixelFormat::B8G8R8A8UIntNormalized, BUFFERS, size)
            .map_err(|e| err("屏幕捕获", e))?;
        let reader = std::thread::current();
        let _ = pool.FrameArrived(&TypedEventHandler::new(move |_, _| {
            reader.unpark();
            Ok(())
        }));
        let session = pool.CreateCaptureSession(&item).map_err(|e| err("屏幕捕获", e))?;
        let _ = session.SetIsCursorCaptureEnabled(true);
        // 旧系统没有下面两个选项，失败了也不影响：去掉黄色边框；允许超过 60 帧
        let _ = session.SetIsBorderRequired(false);
        let _ = session.SetMinUpdateInterval(TimeSpan { Duration: 10_000 });
        session.StartCapture().map_err(|e| err("无法开始屏幕捕获", e))?;
        Ok(Capture { pool, session, size, closed, target, _item: item })
    }

    pub fn size(&self) -> (u32, u32) {
        dims(self.size)
    }

    /// 窗口被关掉，或者显示器被拔掉。
    pub fn closed(&self) -> bool {
        self.target.gone() || self.closed.load(Ordering::Relaxed)
    }

    /// 最新的一帧；中间积压的直接跳过。没有新画面时返回 None。
    /// 尺寸变了以后也返回 None，要看 size，照新的尺寸重新开一个。
    pub fn latest(&mut self) -> Option<Frame> {
        let mut last: Option<Direct3D11CaptureFrame> = None;
        while let Ok(f) = self.pool.TryGetNextFrame() {
            if let Some(old) = last.replace(f) {
                let _ = old.Close();
            }
        }
        let frame = last?;
        let content = frame.ContentSize().ok()?;
        if content != self.size {
            // 缓冲还是原来的大小，这一帧可能是裁切过的，丢掉
            self.size = content;
            let _ = frame.Close();
            return None;
        }
        let texture = unsafe { frame.Surface().ok()?.cast::<IDirect3DDxgiInterfaceAccess>().ok()?.GetInterface().ok()? };
        Some(Frame { frame, texture, size: dims(content) })
    }
}

impl Drop for Capture {
    fn drop(&mut self) {
        let _ = self.session.Close();
        let _ = self.pool.Close();
    }
}
