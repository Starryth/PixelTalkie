// 观看别人的共享：向共享者要一条只收不发的 WebRTC 连接
import { log } from "./log";
import type { SignalData } from "./signal";

const ANSWER_TIMEOUT = 12_000;
let serial = 0;

export class Watch {
  readonly sid = ++serial;
  readonly stream = new MediaStream();
  private pc = new RTCPeerConnection({ bundlePolicy: "max-bundle" });
  private timer = 0;
  private done = false;

  constructor(
    readonly owner: number,
    private send: (data: SignalData) => void,
    private onReady: () => void,
    private onEnd: (reason: string) => void,
  ) {
    void this.start();
  }

  private async start() {
    const { pc } = this;
    const video = pc.addTransceiver("video", { direction: "recvonly" });
    const audio = pc.addTransceiver("audio", { direction: "recvonly" });
    const codecs = RTCRtpReceiver.getCapabilities("video")!.codecs;
    const wanted = codecs.filter((c) => /h264|rtx/i.test(c.mimeType));
    video.setCodecPreferences(wanted);
    // 尽量不缓冲，画面跟手更重要
    for (const t of [video, audio]) (t.receiver as RTCRtpReceiver & { jitterBufferTarget: number | null }).jitterBufferTarget = 0;
    pc.ontrack = ({ track }) => this.stream.addTrack(track);
    pc.onconnectionstatechange = () => {
      if (pc.connectionState === "connected") {
        clearTimeout(this.timer);
        this.onReady();
      } else if (pc.connectionState === "failed") this.fail("和共享者的连接断开了");
    };
    this.timer = window.setTimeout(() => this.fail("连接共享者超时"), ANSWER_TIMEOUT);
    const offer = await pc.createOffer();
    // 默认只解码单声道，电脑声音要立体声
    offer.sdp = offer.sdp!.replace(/(a=fmtp:\d+ minptime=\d+)/g, "$1;stereo=1;sprop-stereo=1");
    await pc.setLocalDescription(offer);
    await gathered(pc);
    if (!this.done) {
      // 浏览器可能用 xxx.local 代替本机地址，共享方认不出来，去掉
      const sdp = pc.localDescription!.sdp.replace(/a=candidate:.*\.local .*\r\n/g, "");
      this.send({ k: "watch", sid: this.sid, sdp });
    }
  }

  async answer(sdp: string) {
    if (this.done) return;
    await this.pc.setRemoteDescription({ type: "answer", sdp }).catch((e) => {
      log.warn("观看连接的应答用不了", e);
      this.fail("无法建立观看连接");
    });
  }

  fail(reason: string) {
    if (this.done) return;
    log.warn(`看不了 ${this.owner} 的共享`, reason);
    this.close();
    this.onEnd(reason);
  }

  stats() {
    return this.pc.getStats();
  }

  close() {
    if (this.done) return;
    this.done = true;
    clearTimeout(this.timer);
    this.pc.onconnectionstatechange = null;
    this.pc.close();
  }
}

/** 本机地址通常瞬间就收集完，最多等一秒。 */
function gathered(pc: RTCPeerConnection): Promise<void> {
  if (pc.iceGatheringState === "complete") return Promise.resolve();
  return new Promise((resolve) => {
    const timer = setTimeout(resolve, 1000);
    pc.onicegatheringstatechange = () => {
      if (pc.iceGatheringState === "complete") {
        clearTimeout(timer);
        resolve();
      }
    };
  });
}
