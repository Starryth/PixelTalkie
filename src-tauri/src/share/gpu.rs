//! Direct3D 11 设备，以及把抓到的 BGRA 画面在显卡上缩放并转成编码器要的 NV12。
//! 做法参考了 GOS 项目（MIT 许可，见 THIRD_PARTY_NOTICES.md）。

use std::{mem::ManuallyDrop, sync::Mutex};

use windows::{
    core::{Interface, BOOL},
    Win32::{
        Foundation::{HANDLE, HMODULE, NTSTATUS, RECT},
        Graphics::{
            Direct3D::{D3D_DRIVER_TYPE_UNKNOWN, D3D_FEATURE_LEVEL_11_0, D3D_FEATURE_LEVEL_11_1},
            Direct3D11::*,
            Dxgi::{Common::*, *},
            Gdi::HMONITOR,
        },
        System::Threading::GetCurrentProcess,
    },
};

pub fn err(what: &str, e: windows::core::Error) -> String {
    format!("{what}：{}（0x{:08X}）", e.message(), e.code().0 as u32)
}

pub type Luid = (u32, i32);

fn adapters() -> Result<Vec<(IDXGIAdapter1, DXGI_ADAPTER_DESC1)>, String> {
    unsafe {
        let factory: IDXGIFactory1 = CreateDXGIFactory1().map_err(|e| err("无法访问显卡", e))?;
        let mut list = Vec::new();
        let mut i = 0;
        while let Ok(a) = factory.EnumAdapters1(i) {
            i += 1;
            if let Ok(d) = a.GetDesc1() {
                if d.Flags & DXGI_ADAPTER_FLAG_SOFTWARE.0 as u32 == 0 {
                    list.push((a, d));
                }
            }
        }
        Ok(list)
    }
}

/// 所有硬件显卡；接着指定显示器的那张排在最前面（少一次跨显卡拷贝）。
pub fn adapter_order(monitor: HMONITOR) -> Vec<Luid> {
    let mut list: Vec<(bool, Luid)> = adapters()
        .unwrap_or_default()
        .iter()
        .map(|(a, d)| {
            let mut owns = false;
            let mut j = 0;
            while let Ok(o) = unsafe { a.EnumOutputs(j) } {
                j += 1;
                owns |= unsafe { o.GetDesc() }.is_ok_and(|od| od.Monitor == monitor);
            }
            (owns, (d.AdapterLuid.LowPart, d.AdapterLuid.HighPart))
        })
        .collect();
    list.sort_by_key(|(owns, _)| !owns);
    list.into_iter().map(|(_, l)| l).collect()
}

// 显卡在进程之间分配时间的级别（D3DKMT_SCHEDULINGPRIORITYCLASS）。
// 不用更高的 REALTIME：开着硬件加速 GPU 计划、显存又快满时，N 卡的编码器会卡死
const CLASS_NORMAL: i32 = 2;
const CLASS_ABOVE_NORMAL: i32 = 3;
const CLASS_HIGH: i32 = 4;
/// 设备自己的优先级，-7 到 7，默认 0
const THREAD_PRIORITY: i32 = 7;

windows::core::link!("gdi32.dll" "system" fn D3DKMTSetProcessSchedulingPriorityClass(process: HANDLE, class: i32) -> NTSTATUS);

fn set_class(class: i32) -> bool {
    unsafe { D3DKMTSetProcessSchedulingPriorityClass(GetCurrentProcess(), class) }.is_ok()
}

/// 级别是整个进程共用的，所以要数还有几个设备在用：重开共享时，旧设备可能比新设备晚释放。
struct ProcessClass {
    users: usize,
    class: i32,
}

static PROCESS_CLASS: Mutex<ProcessClass> = Mutex::new(ProcessClass { users: 0, class: CLASS_NORMAL });

impl ProcessClass {
    /// 返回实际生效的级别。没有管理员权限可能会被拒绝，那就维持原样。
    fn add(&mut self, mut set: impl FnMut(i32) -> bool) -> i32 {
        if self.users == 0 {
            self.class = [CLASS_HIGH, CLASS_ABOVE_NORMAL].into_iter().find(|&c| set(c)).unwrap_or(CLASS_NORMAL);
        }
        self.users += 1;
        self.class
    }

    fn remove(&mut self, mut set: impl FnMut(i32) -> bool) {
        self.users -= 1;
        if self.users == 0 && self.class != CLASS_NORMAL {
            set(CLASS_NORMAL);
        }
    }
}

/// 共享期间尽量让抓屏、转换和编码排在游戏前面；释放时调回去。
struct Boost;

impl Boost {
    fn raise(device: &ID3D11Device, vendor: u32) -> Boost {
        let class = match PROCESS_CLASS.lock().unwrap().add(set_class) {
            CLASS_HIGH => "高",
            CLASS_ABOVE_NORMAL => "高于正常",
            _ => "正常（调高被拒绝）",
        };
        let thread = match device.cast::<IDXGIDevice>().and_then(|d| unsafe { d.SetGPUThreadPriority(THREAD_PRIORITY) }) {
            Ok(()) => THREAD_PRIORITY.to_string(),
            Err(e) => err("未调高", e),
        };
        log::info!("显卡 {vendor:04X} 的优先级：进程 {class}，设备 {thread}");
        Boost
    }
}

impl Drop for Boost {
    fn drop(&mut self) {
        PROCESS_CLASS.lock().unwrap().remove(set_class);
    }
}

pub struct Gpu {
    pub device: ID3D11Device,
    pub context: ID3D11DeviceContext,
    pub vendor: u32,
    pub luid: Luid,
    _boost: Boost,
}

impl Gpu {
    pub fn new(luid: Luid) -> Result<Gpu, String> {
        let list = adapters()?;
        let (adapter, desc) = list
            .iter()
            .find(|(_, d)| (d.AdapterLuid.LowPart, d.AdapterLuid.HighPart) == luid)
            .ok_or("找不到显卡")?;
        let (mut device, mut context) = (None, None);
        unsafe {
            D3D11CreateDevice(
                adapter,
                D3D_DRIVER_TYPE_UNKNOWN,
                HMODULE::default(),
                D3D11_CREATE_DEVICE_BGRA_SUPPORT | D3D11_CREATE_DEVICE_VIDEO_SUPPORT,
                Some(&[D3D_FEATURE_LEVEL_11_1, D3D_FEATURE_LEVEL_11_0]),
                D3D11_SDK_VERSION,
                Some(&mut device),
                None,
                Some(&mut context),
            )
            .map_err(|e| err("无法使用显卡", e))?;
        }
        let device: ID3D11Device = device.ok_or("无法使用显卡")?;
        let context = context.ok_or("无法使用显卡")?;
        // 抓屏和编码器会在各自的线程里用同一个设备
        if let Ok(mt) = device.cast::<ID3D11Multithread>() {
            unsafe {
                let _ = mt.SetMultithreadProtected(true);
            }
        }
        let _boost = Boost::raise(&device, desc.VendorId);
        Ok(Gpu { device, context, vendor: desc.VendorId, luid, _boost })
    }
}

fn texture(dev: &ID3D11Device, w: u32, h: u32, format: DXGI_FORMAT, bind: D3D11_BIND_FLAG) -> windows::core::Result<ID3D11Texture2D> {
    let desc = D3D11_TEXTURE2D_DESC {
        Width: w,
        Height: h,
        MipLevels: 1,
        ArraySize: 1,
        Format: format,
        SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
        Usage: D3D11_USAGE_DEFAULT,
        BindFlags: bind.0 as u32,
        CPUAccessFlags: 0,
        MiscFlags: 0,
    };
    let mut t = None;
    unsafe { dev.CreateTexture2D(&desc, None, Some(&mut t))? };
    Ok(t.expect("CreateTexture2D succeeded without a texture"))
}

/// 编码是异步的：一帧还在编码时，下一帧要写到另一张纹理上。
const OUTPUTS: usize = 6;

pub struct Converter {
    video: ID3D11VideoContext,
    context: ID3D11DeviceContext,
    processor: ID3D11VideoProcessor,
    /// 抓屏纹理先拷到这里：抓屏缓冲可以立刻归还，尺寸也固定
    input: ID3D11Texture2D,
    input_view: ID3D11VideoProcessorInputView,
    outputs: Vec<(ID3D11Texture2D, ID3D11VideoProcessorOutputView)>,
    next: usize,
    pub source: (u32, u32),
    pub target: (u32, u32),
}

impl Converter {
    pub fn new(gpu: &Gpu, source: (u32, u32), target: (u32, u32), fps: u32) -> Result<Converter, String> {
        unsafe {
            let device: ID3D11VideoDevice = gpu.device.cast().map_err(|e| err("显卡不支持视频处理", e))?;
            let video: ID3D11VideoContext = gpu.context.cast().map_err(|e| err("显卡不支持视频处理", e))?;
            let rate = DXGI_RATIONAL { Numerator: fps, Denominator: 1 };
            let content = D3D11_VIDEO_PROCESSOR_CONTENT_DESC {
                InputFrameFormat: D3D11_VIDEO_FRAME_FORMAT_PROGRESSIVE,
                InputFrameRate: rate,
                InputWidth: source.0,
                InputHeight: source.1,
                OutputFrameRate: rate,
                OutputWidth: target.0,
                OutputHeight: target.1,
                Usage: D3D11_VIDEO_USAGE_OPTIMAL_SPEED,
            };
            let enumerator = device.CreateVideoProcessorEnumerator(&content).map_err(|e| err("画面转换", e))?;
            let processor = device.CreateVideoProcessor(&enumerator, 0).map_err(|e| err("画面转换", e))?;

            let input = texture(
                &gpu.device,
                source.0,
                source.1,
                DXGI_FORMAT_B8G8R8A8_UNORM,
                D3D11_BIND_RENDER_TARGET | D3D11_BIND_SHADER_RESOURCE,
            )
            .map_err(|e| err("画面缓冲", e))?;
            let input_desc = D3D11_VIDEO_PROCESSOR_INPUT_VIEW_DESC {
                FourCC: 0,
                ViewDimension: D3D11_VPIV_DIMENSION_TEXTURE2D,
                Anonymous: D3D11_VIDEO_PROCESSOR_INPUT_VIEW_DESC_0 { Texture2D: D3D11_TEX2D_VPIV { MipSlice: 0, ArraySlice: 0 } },
            };
            let mut input_view = None;
            device
                .CreateVideoProcessorInputView(&input, &enumerator, &input_desc, Some(&mut input_view))
                .map_err(|e| err("画面转换", e))?;

            let output_desc = D3D11_VIDEO_PROCESSOR_OUTPUT_VIEW_DESC {
                ViewDimension: D3D11_VPOV_DIMENSION_TEXTURE2D,
                Anonymous: D3D11_VIDEO_PROCESSOR_OUTPUT_VIEW_DESC_0 { Texture2D: D3D11_TEX2D_VPOV { MipSlice: 0 } },
            };
            let mut outputs = Vec::with_capacity(OUTPUTS);
            for _ in 0..OUTPUTS {
                // 有的编码器要求带 VIDEO_ENCODER 标记，有的显卡又不支持，两种都试
                let t = texture(&gpu.device, target.0, target.1, DXGI_FORMAT_NV12, D3D11_BIND_RENDER_TARGET | D3D11_BIND_VIDEO_ENCODER)
                    .or_else(|_| texture(&gpu.device, target.0, target.1, DXGI_FORMAT_NV12, D3D11_BIND_RENDER_TARGET))
                    .map_err(|e| err("画面缓冲", e))?;
                let mut v = None;
                device.CreateVideoProcessorOutputView(&t, &enumerator, &output_desc, Some(&mut v)).map_err(|e| err("画面转换", e))?;
                outputs.push((t, v.ok_or("画面转换失败")?));
            }

            // 全范围 sRGB → 有限范围 BT.709，和编码器里声明的颜色一致
            if let Ok(v1) = video.cast::<ID3D11VideoContext1>() {
                v1.VideoProcessorSetStreamColorSpace1(&processor, 0, DXGI_COLOR_SPACE_RGB_FULL_G22_NONE_P709);
                v1.VideoProcessorSetOutputColorSpace1(&processor, DXGI_COLOR_SPACE_YCBCR_STUDIO_G22_LEFT_P709);
            }
            video.VideoProcessorSetStreamFrameFormat(&processor, 0, D3D11_VIDEO_FRAME_FORMAT_PROGRESSIVE);
            video.VideoProcessorSetStreamAutoProcessingMode(&processor, 0, false);
            let whole = |s: (u32, u32)| RECT { left: 0, top: 0, right: s.0 as i32, bottom: s.1 as i32 };
            video.VideoProcessorSetStreamSourceRect(&processor, 0, true, Some(&whole(source)));
            video.VideoProcessorSetOutputTargetRect(&processor, true, Some(&whole(target)));

            Ok(Converter {
                video,
                context: gpu.context.clone(),
                processor,
                input,
                input_view: input_view.ok_or("画面转换失败")?,
                outputs,
                next: 0,
                source,
                target,
            })
        }
    }

    /// 存下抓到的画面，之后可以反复转换（画面静止时要重复编码）。
    pub fn store(&self, frame: &ID3D11Texture2D) {
        let area = D3D11_BOX { left: 0, top: 0, front: 0, right: self.source.0, bottom: self.source.1, back: 1 };
        unsafe { self.context.CopySubresourceRegion(&self.input, 0, 0, 0, 0, frame, 0, Some(&area)) };
    }

    pub fn convert(&mut self) -> Result<ID3D11Texture2D, String> {
        let (texture, view) = &self.outputs[self.next];
        self.next = (self.next + 1) % self.outputs.len();
        let mut streams = [D3D11_VIDEO_PROCESSOR_STREAM {
            Enable: BOOL(1),
            pInputSurface: ManuallyDrop::new(Some(self.input_view.clone())),
            ..Default::default()
        }];
        let r = unsafe { self.video.VideoProcessorBlt(&self.processor, view, 0, &streams) };
        unsafe { ManuallyDrop::drop(&mut streams[0].pInputSurface) };
        r.map_err(|e| err("画面转换", e))?;
        Ok(texture.clone())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 只记下要设成哪一级，不动测试进程自己的级别。
    fn run(allowed: &[i32], steps: &str) -> (Vec<i32>, i32) {
        let mut shared = ProcessClass { users: 0, class: CLASS_NORMAL };
        let mut calls = Vec::new();
        for step in steps.chars() {
            let set = |c| {
                calls.push(c);
                allowed.contains(&c)
            };
            match step {
                '+' => _ = shared.add(set),
                _ => shared.remove(set),
            }
        }
        (calls, shared.class)
    }

    #[test]
    fn class_returns_to_normal_only_after_the_last_device() {
        let all = [CLASS_NORMAL, CLASS_ABOVE_NORMAL, CLASS_HIGH];
        assert_eq!(run(&all, "++-").0, [CLASS_HIGH]);
        assert_eq!(run(&all, "++--").0, [CLASS_HIGH, CLASS_NORMAL]);
        // 第一张显卡不行、换下一张
        assert_eq!(run(&all, "+-+").0, [CLASS_HIGH, CLASS_NORMAL, CLASS_HIGH]);
    }

    #[test]
    fn refused_class_falls_back() {
        assert_eq!(run(&[CLASS_NORMAL, CLASS_ABOVE_NORMAL], "+"), (vec![CLASS_HIGH, CLASS_ABOVE_NORMAL], CLASS_ABOVE_NORMAL));
        // 都被拒绝就从没调高过，也不用调回去
        assert_eq!(run(&[], "+-"), (vec![CLASS_HIGH, CLASS_ABOVE_NORMAL], CLASS_NORMAL));
    }
}
