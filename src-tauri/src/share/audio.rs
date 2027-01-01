//! 共享电脑声音。共享整个屏幕时录下除本软件以外的所有声音（否则队友会听到自己说话的回声）；
//! 共享单个窗口时只录那个程序的声音。

use std::{
    collections::VecDeque,
    sync::{mpsc::SyncSender, Arc},
    time::{Duration, Instant},
};

use pixeltalkie_core::rate::AUDIO_KBPS;
use tokio::sync::broadcast;
use unsafe_libopus::{
    opus_encode_float, opus_encoder_create, opus_encoder_ctl, opus_encoder_destroy, OpusEncoder, OPUS_APPLICATION_AUDIO,
    OPUS_OK, OPUS_SET_BITRATE_REQUEST,
};
use wasapi::{AudioClient, Direction, SampleType, StreamMode, WaveFormat};

use super::{AudioFrame, Control};

const RATE: usize = 48_000;
/// 20 毫秒
const FRAME: usize = 960;
const CHANNELS: usize = 2;
/// 落后真实时间这么多就补静音：没有程序出声时系统不会给数据
const GAP: u64 = (RATE / 25) as u64;

struct Opus(*mut OpusEncoder);

impl Opus {
    fn new() -> Result<Opus, String> {
        let mut error = 0;
        let e = unsafe { opus_encoder_create(RATE as i32, CHANNELS as i32, OPUS_APPLICATION_AUDIO, &mut error) };
        if e.is_null() || error != OPUS_OK {
            return Err(format!("声音编码器启动失败（{error}）"));
        }
        unsafe { opus_encoder_ctl!(e, OPUS_SET_BITRATE_REQUEST, (AUDIO_KBPS * 1000) as i32) };
        Ok(Opus(e))
    }

    fn encode(&mut self, pcm: &[f32]) -> Option<Arc<[u8]>> {
        debug_assert_eq!(pcm.len(), FRAME * CHANNELS);
        let mut out = [0u8; 1275];
        let n = unsafe { opus_encode_float(self.0, pcm.as_ptr(), FRAME as i32, out.as_mut_ptr(), out.len() as i32) };
        (n > 0).then(|| Arc::from(&out[..n as usize]))
    }
}

impl Drop for Opus {
    fn drop(&mut self) {
        unsafe { opus_encoder_destroy(self.0) };
    }
}

#[derive(Clone, Copy)]
pub enum Scope {
    /// 只录这个程序
    Only(u32),
    /// 录除了这个程序以外的全部声音
    Except(u32),
}

/// 一直录到共享结束。ready 里告诉对方录不录得到；中途断了就隔一会儿重新开始。
pub fn keep_running(control: &Control, scope: Scope, start: Instant, tx: &broadcast::Sender<AudioFrame>, ready: SyncSender<bool>) {
    let mut ready = Some(ready);
    // 已经发到第几个采样。重新开始时不能往回走
    let mut next = 0;
    while !control.stopped() {
        let Err(e) = run(control, scope, start, tx, &mut ready, &mut next) else { return };
        log::warn!("{e}");
        if let Some(r) = ready.take() {
            // 一开始就录不到，多半是系统太旧
            let _ = r.send(false);
            return;
        }
        std::thread::sleep(Duration::from_secs(1));
    }
}

fn run(
    control: &Control,
    scope: Scope,
    start: Instant,
    tx: &broadcast::Sender<AudioFrame>,
    ready: &mut Option<SyncSender<bool>>,
    next: &mut u64,
) -> Result<(), String> {
    let fail = |e: wasapi::WasapiError| format!("无法录制电脑声音：{e}");
    super::init_thread();
    let (pid, only_this) = match scope {
        Scope::Only(p) => (p, true),
        Scope::Except(p) => (p, false),
    };
    let mut client = AudioClient::new_application_loopback_client(pid, only_this).join().map_err(fail)?;
    let format = WaveFormat::new(32, 32, SampleType::Float, RATE, CHANNELS, None);
    client
        .initialize_client(&format, Direction::Capture, StreamMode::EventsShared { autoconvert: true, buffer_duration_hns: 200_000 }, None)
        .map_err(fail)?;
    let event = client.set_get_eventhandle().map_err(fail)?;
    let capture = client.get_audiocaptureclient().map_err(fail)?;
    let mut opus = Opus::new()?;
    client.start_stream().map_err(fail)?;
    if let Some(r) = ready.take() {
        let _ = r.send(true);
    }

    let begin = Instant::now();
    let offset = ((begin - start).as_micros() as u64 * RATE as u64 / 1_000_000).max(*next);
    let mut raw: VecDeque<u8> = VecDeque::new();
    let mut pcm: Vec<f32> = Vec::with_capacity(FRAME * CHANNELS * 4);
    let mut sent = 0u64;
    while !control.stopped() {
        let _ = event.wait_for_event(20);
        while capture.get_next_packet_size().map_err(fail)?.is_some_and(|n| n > 0) {
            capture.read_from_device_to_deque(&mut raw).map_err(fail)?;
        }
        let bytes = raw.make_contiguous();
        let whole = bytes.len() / 4 * 4;
        pcm.extend(bytes[..whole].chunks_exact(4).map(|b| f32::from_le_bytes([b[0], b[1], b[2], b[3]]).clamp(-1.0, 1.0)));
        raw.drain(..whole);

        let due = begin.elapsed().as_micros() as u64 * RATE as u64 / 1_000_000;
        let have = sent + (pcm.len() / CHANNELS) as u64;
        if have + GAP < due {
            // 电脑睡眠后醒来会一下子差出几小时，全补上要占满一个核很久，所以最多补一秒，其余跳过
            let skip = (due - have).saturating_sub(RATE as u64);
            sent += skip;
            pcm.resize(pcm.len() + (due - have - skip) as usize * CHANNELS, 0.0);
        }

        while pcm.len() >= FRAME * CHANNELS {
            let frame = &pcm[..FRAME * CHANNELS];
            control.audio_peak(frame.iter().fold(0f32, |m, x| m.max(x.abs())));
            if let Some(data) = opus.encode(frame) {
                let _ = tx.send(AudioFrame { data, samples: offset + sent, at: Instant::now() - Duration::from_millis(20) });
            }
            pcm.drain(..FRAME * CHANNELS);
            sent += FRAME as u64;
            *next = offset + sent;
        }
    }
    let _ = client.stop_stream();
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn encodes_a_tone() {
        let mut o = Opus::new().unwrap();
        let pcm: Vec<f32> = (0..FRAME).flat_map(|i| [(i as f32 * 0.05).sin() * 0.3; 2]).collect();
        let n = (0..10).map(|_| o.encode(&pcm).unwrap().len()).max().unwrap();
        assert!(n > 40, "音调应该占用实际码率，得到 {n} 字节");
    }
}
