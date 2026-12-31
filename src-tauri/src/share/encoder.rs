//! 用显卡把画面编成 H.264（Media Foundation：NVIDIA NVENC、AMD AMF、Intel Quick Sync，以及 ARM 电脑上的高通）。
//! 输入是显存里的纹理，画面全程不经过内存。各家驱动的设置参考了 GOS 项目（MIT 许可，见 THIRD_PARTY_NOTICES.md）。

use std::mem::ManuallyDrop;

use windows::{
    core::{Interface, GUID, PWSTR},
    Win32::{
        Graphics::Direct3D11::ID3D11Texture2D,
        Media::MediaFoundation::*,
        System::{Com::CoTaskMemFree, Variant::VARIANT},
    },
};

use super::gpu::{err, Gpu};

const VENDOR_INTEL: u32 = 0x8086;
/// 高通不用 PCI 编号，这是 “QCOM” 四个字母
const VENDOR_QUALCOMM: u32 = u32::from_le_bytes(*b"QCOM");

/// 编码器上标的厂商名
fn vendor_label(vendor: u32) -> String {
    match vendor {
        VENDOR_QUALCOMM => "VEN_QCOM".into(),
        v => format!("VEN_{v:04X}"),
    }
}

pub struct Encoded {
    pub data: Vec<u8>,
    pub key: bool,
    /// 送进编码器时给的时间（微秒）
    pub time_us: u64,
}

pub struct Encoder {
    activate: IMFActivate,
    transform: IMFTransform,
    events: IMFMediaEventGenerator,
    settings: ICodecAPI,
    _manager: IMFDXGIDeviceManager,
    provides_samples: bool,
    output_size: u32,
    /// 编码器还想要几帧输入
    wanted: u32,
    header: Vec<u8>,
    frame_time: i64,
    peak_limited: bool,
    kbps: u32,
    pub name: String,
}

fn pack(hi: u32, lo: u32) -> u64 {
    ((hi as u64) << 32) | lo as u64
}

unsafe fn string(a: &IMFActivate, key: &GUID) -> String {
    let (mut p, mut n) = (PWSTR::null(), 0u32);
    if a.GetAllocatedString(key, &mut p, &mut n).is_err() {
        return String::new();
    }
    let s = p.to_string().unwrap_or_default();
    CoTaskMemFree(Some(p.0 as *const _));
    s
}

/// 指定显卡上的 H.264 硬件编码器。
unsafe fn find(gpu: &Gpu) -> Option<IMFActivate> {
    let info = |sub| MFT_REGISTER_TYPE_INFO { guidMajorType: MFMediaType_Video, guidSubtype: sub };
    let (input, output) = (info(MFVideoFormat_NV12), info(MFVideoFormat_H264));
    let mut attrs = None;
    MFCreateAttributes(&mut attrs, 1).ok()?;
    let attrs = attrs?;
    let luid: Vec<u8> = gpu.luid.0.to_le_bytes().into_iter().chain(gpu.luid.1.to_le_bytes()).collect();
    attrs.SetBlob(&MFT_ENUM_ADAPTER_LUID, &luid).ok()?;
    let (mut arr, mut n): (*mut Option<IMFActivate>, u32) = (std::ptr::null_mut(), 0);
    MFTEnum2(
        MFT_CATEGORY_VIDEO_ENCODER,
        MFT_ENUM_FLAG_HARDWARE | MFT_ENUM_FLAG_SORTANDFILTER,
        Some(&input),
        Some(&output),
        &attrs,
        &mut arr,
        &mut n,
    )
    .ok()?;
    if arr.is_null() {
        return None;
    }
    let list: Vec<IMFActivate> = std::slice::from_raw_parts_mut(arr, n as usize).iter_mut().filter_map(Option::take).collect();
    CoTaskMemFree(Some(arr as *const _));
    // 按显卡筛选有时会漏进别家的编码器，再按厂商核对一次
    let vendor = vendor_label(gpu.vendor);
    list.into_iter().find(|a| string(a, &MFT_ENUM_HARDWARE_VENDOR_ID_Attribute).eq_ignore_ascii_case(&vendor))
}

/// 画质的上限，数字越小越清楚；到 20 肉眼已经看不出和原画的差别
const FINEST_QP: u32 = 20;

/// 码流里是否带有 SPS（解码必需的参数）。
fn has_sps(d: &[u8]) -> bool {
    d.windows(4).any(|w| w[..3] == [0, 0, 1] && w[3] & 0x1f == 7)
}

impl Encoder {
    pub fn new(gpu: &Gpu, (width, height): (u32, u32), fps: u32, kbps: u32) -> Result<Encoder, String> {
        unsafe {
            let activate = find(gpu).ok_or("这张显卡没有可用的 H.264 编码器")?;
            let name = string(&activate, &MFT_FRIENDLY_NAME_Attribute);
            let transform: IMFTransform = activate.ActivateObject().map_err(|e| err("无法启动显卡编码器", e))?;
            let attrs = transform.GetAttributes().map_err(|e| err("显卡编码器", e))?;
            attrs.SetUINT32(&MF_TRANSFORM_ASYNC_UNLOCK, 1).map_err(|e| err("显卡编码器", e))?;
            let _ = attrs.SetUINT32(&MF_LOW_LATENCY, 1);

            let (mut token, mut manager) = (0u32, None);
            MFCreateDXGIDeviceManager(&mut token, &mut manager).map_err(|e| err("显卡编码器", e))?;
            let manager = manager.ok_or("显卡编码器初始化失败")?;
            manager.ResetDevice(&gpu.device, token).map_err(|e| err("显卡编码器", e))?;
            transform
                .ProcessMessage(MFT_MESSAGE_SET_D3D_MANAGER, manager.as_raw() as usize)
                .map_err(|e| err("编码器无法使用这张显卡", e))?;

            let settings: ICodecAPI = transform.cast().map_err(|e| err("显卡编码器", e))?;
            let set = |key: &GUID, v: VARIANT| settings.SetValue(key, &v);
            // Intel 的固定码率模式不理会中途改码率，要用限制峰值的可变码率
            let peak_limited = gpu.vendor == VENDOR_INTEL
                && set(&CODECAPI_AVEncCommonRateControlMode, (eAVEncCommonRateControlMode_PeakConstrainedVBR.0 as u32).into()).is_ok();
            if !peak_limited {
                let _ = set(&CODECAPI_AVEncCommonRateControlMode, (eAVEncCommonRateControlMode_CBR.0 as u32).into());
            }
            let _ = set(&CODECAPI_AVEncCommonMeanBitRate, (kbps * 1000).into());
            if peak_limited {
                let _ = set(&CODECAPI_AVEncCommonMaxBitRate, (kbps * 1000).into());
            }
            let _ = set(&CODECAPI_AVLowLatencyMode, true.into());
            let _ = set(&CODECAPI_AVEncMPVDefaultBPictureCount, 0u32.into());
            let _ = set(&CODECAPI_AVEncCommonBufferSize, (kbps * 1000 / fps * 4).into());
            // 高通默认的场景会自己丢帧（Chromium 和 FFmpeg 也这样设）
            if gpu.vendor == VENDOR_QUALCOMM {
                let _ = set(&CODECAPI_AVScenarioInfo, (eAVScenarioInfo_CameraRecord.0 as u32).into());
            }
            // 已经足够清楚就不再加码，否则画面静止时也会把码率占满
            let _ = set(&CODECAPI_AVEncVideoMinQP, FINEST_QP.into());
            // 完整画面只在需要时才发（有人加入、丢包），定期发会让画质周期性变糊
            if set(&CODECAPI_AVEncMPVGOPSize, (fps * 300).into()).is_err() {
                let _ = set(&CODECAPI_AVEncMPVGOPSize, (fps * 10).into());
            }

            let out = MFCreateMediaType().map_err(|e| err("编码格式", e))?;
            (|| {
                out.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)?;
                out.SetGUID(&MF_MT_SUBTYPE, &MFVideoFormat_H264)?;
                out.SetUINT32(&MF_MT_AVG_BITRATE, kbps * 1000)?;
                out.SetUINT64(&MF_MT_FRAME_SIZE, pack(width, height))?;
                out.SetUINT64(&MF_MT_FRAME_RATE, pack(fps, 1))?;
                out.SetUINT64(&MF_MT_PIXEL_ASPECT_RATIO, pack(1, 1))?;
                out.SetUINT32(&MF_MT_INTERLACE_MODE, MFVideoInterlace_Progressive.0 as u32)?;
                out.SetUINT32(&MF_MT_MPEG2_PROFILE, eAVEncH264VProfile_High.0 as u32)?;
                out.SetUINT32(&MF_MT_VIDEO_NOMINAL_RANGE, MFNominalRange_16_235.0 as u32)?;
                out.SetUINT32(&MF_MT_YUV_MATRIX, MFVideoTransferMatrix_BT709.0 as u32)?;
                out.SetUINT32(&MF_MT_VIDEO_PRIMARIES, MFVideoPrimaries_BT709.0 as u32)?;
                out.SetUINT32(&MF_MT_TRANSFER_FUNCTION, MFVideoTransFunc_709.0 as u32)?;
                transform.SetOutputType(0, &out, 0)
            })()
            .map_err(|e| err(&format!("显卡编码器不支持 {width}×{height} {fps} 帧"), e))?;

            let mut accepted = false;
            for i in 0.. {
                let Ok(t) = transform.GetInputAvailableType(0, i) else { break };
                if t.GetGUID(&MF_MT_SUBTYPE).ok() == Some(MFVideoFormat_NV12) {
                    let _ = t.SetUINT64(&MF_MT_FRAME_SIZE, pack(width, height));
                    let _ = t.SetUINT64(&MF_MT_FRAME_RATE, pack(fps, 1));
                    transform.SetInputType(0, &t, 0).map_err(|e| err("编码器输入格式", e))?;
                    accepted = true;
                    break;
                }
            }
            if !accepted {
                return Err("显卡编码器不接受 NV12 画面".into());
            }

            let info = transform.GetOutputStreamInfo(0).map_err(|e| err("显卡编码器", e))?;
            let own = (MFT_OUTPUT_STREAM_PROVIDES_SAMPLES.0 | MFT_OUTPUT_STREAM_CAN_PROVIDE_SAMPLES.0) as u32;
            let header = sequence_header(&transform);
            let events: IMFMediaEventGenerator = transform.cast().map_err(|e| err("显卡编码器", e))?;
            transform.ProcessMessage(MFT_MESSAGE_NOTIFY_BEGIN_STREAMING, 0).map_err(|e| err("无法启动显卡编码器", e))?;
            transform.ProcessMessage(MFT_MESSAGE_NOTIFY_START_OF_STREAM, 0).map_err(|e| err("无法启动显卡编码器", e))?;

            Ok(Encoder {
                activate,
                transform,
                events,
                settings,
                _manager: manager,
                provides_samples: info.dwFlags & own != 0,
                output_size: info.cbSize.max(1 << 20),
                wanted: 0,
                header,
                frame_time: 10_000_000 / fps as i64,
                peak_limited,
                kbps,
                name,
            })
        }
    }

    pub fn wants_input(&self) -> bool {
        self.wanted > 0
    }

    pub fn push(&mut self, frame: &ID3D11Texture2D, time_us: u64, key: bool) -> Result<(), String> {
        unsafe {
            if key {
                let _ = self.settings.SetValue(&CODECAPI_AVEncVideoForceKeyFrame, &VARIANT::from(1u32));
            }
            let buffer = MFCreateDXGISurfaceBuffer(&ID3D11Texture2D::IID, frame, 0, false).map_err(|e| err("编码", e))?;
            if let Ok(len) = buffer.cast::<IMF2DBuffer>().and_then(|b| b.GetContiguousLength()) {
                let _ = buffer.SetCurrentLength(len);
            }
            let sample = MFCreateSample().map_err(|e| err("编码", e))?;
            sample.AddBuffer(&buffer).map_err(|e| err("编码", e))?;
            let _ = sample.SetSampleTime(time_us as i64 * 10);
            let _ = sample.SetSampleDuration(self.frame_time);
            self.transform.ProcessInput(0, &sample, 0).map_err(|e| err("编码", e))?;
            self.wanted = self.wanted.saturating_sub(1);
            Ok(())
        }
    }

    /// 取出已经编好的帧，不等待。
    pub fn pull(&mut self) -> Result<Vec<Encoded>, String> {
        let mut out = Vec::new();
        loop {
            let event = match unsafe { self.events.GetEvent(MF_EVENT_FLAG_NO_WAIT) } {
                Ok(e) => e,
                Err(e) if e.code() == MF_E_NO_EVENTS_AVAILABLE => return Ok(out),
                Err(e) => return Err(err("编码", e)),
            };
            let kind = unsafe { event.GetType() }.unwrap_or(0);
            if kind == METransformNeedInput.0 as u32 {
                self.wanted += 1;
            } else if kind == METransformHaveOutput.0 as u32 {
                out.extend(self.take()?);
            } else if kind == MEError.0 as u32 {
                let code = unsafe { event.GetStatus() }.unwrap_or_default();
                return Err(format!("显卡编码器出错（0x{:08X}）", code.0 as u32));
            }
        }
    }

    fn take(&mut self) -> Result<Option<Encoded>, String> {
        unsafe {
            let sample = if self.provides_samples {
                None
            } else {
                let s = MFCreateSample().map_err(|e| err("编码", e))?;
                let b = MFCreateMemoryBuffer(self.output_size).map_err(|e| err("编码", e))?;
                s.AddBuffer(&b).map_err(|e| err("编码", e))?;
                Some(s)
            };
            let mut buffers = [MFT_OUTPUT_DATA_BUFFER { pSample: ManuallyDrop::new(sample), ..Default::default() }];
            let mut status = 0u32;
            let r = self.transform.ProcessOutput(0, &mut buffers, &mut status);
            let sample = ManuallyDrop::take(&mut buffers[0].pSample);
            ManuallyDrop::drop(&mut buffers[0].pEvents);
            match r {
                Ok(()) => {}
                Err(e) if e.code() == MF_E_TRANSFORM_STREAM_CHANGE => {
                    if let Ok(t) = self.transform.GetOutputAvailableType(0, 0) {
                        let _ = self.transform.SetOutputType(0, &t, 0);
                    }
                    self.header = sequence_header(&self.transform);
                    return Ok(None);
                }
                Err(e) if e.code() == MF_E_TRANSFORM_NEED_MORE_INPUT => return Ok(None),
                Err(e) => return Err(err("编码", e)),
            }
            let Some(sample) = sample else { return Ok(None) };
            let key = sample.GetUINT32(&MFSampleExtension_CleanPoint).unwrap_or(0) != 0;
            let time_us = (sample.GetSampleTime().unwrap_or(0) / 10).max(0) as u64;
            let buffer = sample.ConvertToContiguousBuffer().map_err(|e| err("编码", e))?;
            let (mut p, mut len) = (std::ptr::null_mut(), 0u32);
            buffer.Lock(&mut p, None, Some(&mut len)).map_err(|e| err("编码", e))?;
            let bytes = std::slice::from_raw_parts(p, len as usize);
            let mut data = Vec::with_capacity(bytes.len() + self.header.len());
            if key && !has_sps(bytes) {
                data.extend_from_slice(&self.header);
            }
            data.extend_from_slice(bytes);
            let _ = buffer.Unlock();
            Ok(Some(Encoded { data, key, time_us }))
        }
    }

    /// 编码途中改码率。变化不到 5% 就不动，免得驱动反复调整。
    pub fn set_bitrate(&mut self, kbps: u32) {
        if kbps.abs_diff(self.kbps) * 20 < self.kbps {
            return;
        }
        let set = |key: &GUID| unsafe { self.settings.SetValue(key, &VARIANT::from(kbps * 1000)) };
        // 平均值不能超过峰值，所以升和降的顺序相反
        if self.peak_limited && kbps > self.kbps {
            let _ = set(&CODECAPI_AVEncCommonMaxBitRate);
        }
        let _ = set(&CODECAPI_AVEncCommonMeanBitRate);
        if self.peak_limited && kbps < self.kbps {
            let _ = set(&CODECAPI_AVEncCommonMaxBitRate);
        }
        self.kbps = kbps;
    }
}

impl Drop for Encoder {
    fn drop(&mut self) {
        unsafe {
            let _ = self.transform.ProcessMessage(MFT_MESSAGE_NOTIFY_END_OF_STREAM, 0);
            let _ = self.transform.ProcessMessage(MFT_MESSAGE_COMMAND_FLUSH, 0);
            let _ = self.transform.ProcessMessage(MFT_MESSAGE_NOTIFY_END_STREAMING, 0);
            let _ = self.activate.ShutdownObject();
        }
    }
}

fn sequence_header(t: &IMFTransform) -> Vec<u8> {
    unsafe {
        let Ok(kind) = t.GetOutputCurrentType(0) else { return Vec::new() };
        let Ok(size) = kind.GetBlobSize(&MF_MT_MPEG_SEQUENCE_HEADER) else { return Vec::new() };
        let mut data = vec![0u8; size as usize];
        match kind.GetBlob(&MF_MT_MPEG_SEQUENCE_HEADER, &mut data, None) {
            Ok(()) => data,
            Err(_) => Vec::new(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{has_sps, vendor_label};

    #[test]
    fn vendor_labels() {
        assert_eq!(vendor_label(0x10de), "VEN_10DE");
        assert_eq!(vendor_label(0x8086), "VEN_8086");
        assert_eq!(vendor_label(0x4d4f_4351), "VEN_QCOM");
    }

    #[test]
    fn finds_sps() {
        assert!(has_sps(&[0, 0, 0, 1, 0x09, 0xf0, 0, 0, 0, 1, 0x67, 1, 2]));
        assert!(!has_sps(&[0, 0, 0, 1, 0x65, 1, 2, 3]));
        assert!(!has_sps(&[0, 0, 1]));
    }
}
