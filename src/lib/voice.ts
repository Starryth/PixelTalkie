// 语音：成员两两直连。麦克风先经过 public/voice.js 的处理链；每个人的声音单独调音量，范围 0–200%
import { toDb } from "./loudness";
import { isNative } from "./native";
import { log } from "./log";
import { settings } from "./settings";
import type { Relay, SignalData } from "./signal";

export type LinkState = "connecting" | "ok" | "lost";
/** 往返延迟（毫秒）和最近的丢包率（0–1） */
export type Quality = { rtt: number; loss: number };
/** 成员之间直接传的控制消息，房主断线时靠它商量由谁接任 */
export type Control = { t: "bye" } | { t: "host?" } | { t: "alive" } | { t: "host"; port: number; addrs: string[] };
/** n：邀请的编号，应答时原样带回。0.9.5 起才有 */
type Numbered = SignalData & { n?: number };

const VOICE_BITRATE = 64_000;
const RETRY_AFTER = 4000;
/** 告别消息发出去需要一点时间，之后才断开连接 */
const FAREWELL = 100;
/** 静音这么久之后才停止发送：按住说话时松开又按下很常见，不必每次都停 */
const HANG_UP = 1000;
/** 电平每 50 毫秒看一次，这么多采样正好盖住 */
const METER_SAMPLES = 2048;
let serial = 0;

type Peer = {
  pc: RTCPeerConnection;
  sender: RTCRtpSender;
  /** 由编号较大的一方发起连接，避免两边同时发起 */
  caller: boolean;
  gain: GainNode;
  /** 百分比 */
  volume: number;
  meter: AnalyserNode;
  element: HTMLAudioElement;
  control: RTCDataChannel;
  received: number;
  lost: number;
  /** 只有一个：每次设之前都先清掉旧的 */
  retry: number;
  /** 连续发了几次邀请还没连上 */
  tries: number;
  /** 最近一份邀请的编号 */
  offer: number;
  /** 对方最近发来的一份邀请 */
  asked: Numbered | null;
  queue: Promise<void>;
};

/**
 * 两个编码开关，要写在对方发来的描述里才生效：
 * usedtx：没人说话时几乎不发数据；
 * x-google-*：给浏览器的“探测带宽”设上限。语音码率固定，用不上探测，而一丢包它就会多发几百 kbps 的填充包，越堵越发
 */
function tuneCodec(sdp: string) {
  const id = sdp.match(/a=rtpmap:(\d+) opus\//i)?.[1];
  return id ? sdp.replace(new RegExp(`(a=fmtp:${id} (?!.*usedtx)[^\\r\\n]*)`), "$1;usedtx=1;x-google-start-bitrate=100;x-google-max-bitrate=200") : sdp;
}

/** 每个包顺带上一个包的内容，零星丢包时听不出来。对方不支持时会自动改用普通格式。 */
function preferRedundant(pc: RTCPeerConnection) {
  const codecs = RTCRtpReceiver.getCapabilities?.("audio")?.codecs ?? [];
  const red = codecs.filter((c) => /red/i.test(c.mimeType));
  if (!red.length) return;
  for (const t of pc.getTransceivers()) t.setCodecPreferences?.([...red, ...codecs.filter((c) => !red.includes(c))]);
}

/** 这个设备现在在不在。 */
export const present = (kind: MediaDeviceKind, id: string) =>
  navigator.mediaDevices.enumerateDevices().then(
    (all) => all.some((d) => d.kind === kind && d.deviceId === id),
    () => false,
  );

export class Voice {
  onLink: (id: number, state: LinkState) => void = () => {};
  onControl: (id: number, msg: Control) => void = () => {};
  onMicLost = () => {};
  /** 麦克风不可用的原因；正常时为 null */
  micError: string | null = null;

  private ctx = new AudioContext({
    latencyHint: "interactive",
    // 有的浏览器不允许和麦克风采样率不一致，网页版用默认值
    ...(isNative ? { sampleRate: 48000 } : {}),
    // 每次算 10 毫秒，默认是不到 3 毫秒。正好是降噪一次处理的长度，更省 CPU；不认识这一项的浏览器会忽略它
    renderSizeHint: 480,
  } as AudioContextOptions);
  /** 麦克风接到这里。处理链装不上时，由它自己调音量 */
  /** 正被别的程序占着之类的，过一会儿可能就好 */
  micBusy = false;
  /** 选的麦克风不在，暂时用着系统默认的 */
  micAstray = false;
  private entry = this.ctx.createGain();
  private chain: AudioWorkletNode | null = null;
  private gate = this.ctx.createGain();
  private micMeter = this.meter();
  private uplink = this.ctx.createMediaStreamDestination();
  private monitor = this.ctx.createGain();
  private master = this.ctx.createGain();
  private mic: MediaStream | null = null;
  private micQueue: Promise<void> = Promise.resolve();
  private micNode: MediaStreamAudioSourceNode | null = null;
  private denoiser: Promise<boolean> | null = null;
  private peers = new Map<number, Peer>();
  private samples = new Float32Array(METER_SAMPLES);
  private gain = 1;
  private transmitting = false;
  private sending = true;
  private hangUp = 0;
  private previewing = false;
  private micRequest = 0;

  constructor(
    private selfId: number,
    private send: (to: number, data: Numbered) => void,
  ) {
    this.uplink.channelCount = 1;
    this.entry.connect(this.micMeter);
    this.entry.connect(this.gate).connect(this.uplink);
    this.monitor.gain.value = 0;
    // 从闸门前面接，静音时、没按住说话键时也能试听
    this.entry.connect(this.monitor).connect(this.ctx.destination);
    this.master.connect(this.ctx.destination);
    this.wake();
    document.addEventListener("pointerdown", this.wake);
    // 声卡重置时浏览器会让它停下来，稍等一下再接着放
    this.ctx.addEventListener("statechange", () => setTimeout(this.wake, 500));
  }

  /** 浏览器会暂停没有经过点击的声音，每次点击都顺便恢复一下。 */
  private wake = () => {
    if (this.ctx.state !== "running" && this.ctx.state !== "closed") void this.ctx.resume();
  };

  private meter() {
    const a = this.ctx.createAnalyser();
    a.fftSize = METER_SAMPLES;
    return a;
  }

  /** 装上处理链；装不上时退回直通，由浏览器自带的降噪顶上。 */
  async prepare() {
    try {
      await this.ctx.audioWorklet.addModule("/voice.js");
      const chain = new AudioWorkletNode(this.ctx, "voice", {
        numberOfOutputs: 2,
        outputChannelCount: [1, 1],
        // 麦克风给的是双声道时先合成单声道
        channelCount: 1,
        channelCountMode: "explicit",
      });
      this.entry.disconnect();
      this.entry.connect(chain);
      chain.connect(this.gate, 0);
      chain.connect(this.monitor, 0);
      chain.connect(this.micMeter, 1);
      this.chain = chain;
      // 音量交给处理链调，这里恢复原样（之前可能已经安排了渐变，要先取消）
      this.entry.gain.cancelScheduledValues(0);
      this.entry.gain.setValueAtTime(1, this.ctx.currentTime);
      this.tune({ gain: this.gain, active: this.transmitting || this.previewing });
    } catch (e) {
      log.warn("声音处理不可用", e);
    }
  }

  private tune(set: Partial<{ active: boolean; denoise: boolean; enhance: boolean; gain: number; threshold: number | null }>) {
    this.chain?.port.postMessage(set);
  }

  /** 门槛用电平条的刻度（0–1）；null 表示一直放行。 */
  setThreshold(level: number | null) {
    this.tune({ threshold: level === null ? null : toDb(level) });
  }

  /** 人声增强，随时可以切换，不用重新打开麦克风。 */
  setEnhance(enhance: boolean) {
    this.tune({ enhance });
  }

  /** 试听：把要发出去的声音放给自己听。 */
  setMonitor(on: boolean) {
    this.ramp(this.monitor, on ? 1 : 0);
  }

  /** 设置界面开着时，静音状态下也要能看到麦克风的电平。 */
  setPreview(on: boolean) {
    this.previewing = on;
    this.tune({ active: this.transmitting || on });
  }

  tell(id: number, msg: Control) {
    const c = this.peers.get(id)?.control;
    if (c?.readyState === "open") c.send(JSON.stringify(msg));
  }

  tellAll(msg: Control) {
    this.peers.forEach((_, id) => this.tell(id, msg));
  }

  async quality(id: number): Promise<Quality | null> {
    const p = this.peers.get(id);
    if (!p || p.pc.connectionState !== "connected") return null;
    let rtt = 0;
    let received = 0;
    let lost = 0;
    (await p.pc.getStats()).forEach((s) => {
      if (s.type === "candidate-pair" && s.nominated && s.currentRoundTripTime !== undefined) rtt = s.currentRoundTripTime * 1000;
      if (s.type === "inbound-rtp") [received, lost] = [s.packetsReceived, s.packetsLost];
    });
    const got = received - p.received;
    const missed = Math.max(0, lost - p.lost);
    [p.received, p.lost] = [received, lost];
    return { rtt: Math.round(rtt), loss: got + missed > 0 ? missed / (got + missed) : 0 };
  }

  /** 强力降噪的模型，第一次用到时才加载；它只认 48 kHz。 */
  private loadDenoiser(): Promise<boolean> {
    this.denoiser ??= (async () => {
      const { chain } = this;
      if (!chain || this.ctx.sampleRate !== 48000) return false;
      const load = async (path: string) => {
        const r = await fetch(path);
        if (!r.ok) throw new Error(`${path} ${r.status}`);
        return r.arrayBuffer();
      };
      const [wasm, model] = await Promise.all([load("/denoise.wasm"), load("/denoise.bin")]);
      const answer = new Promise<string>((r) => (chain.port.onmessage = (e) => r(e.data)));
      chain.port.postMessage({ wasm, model }, [wasm, model]);
      const said = await answer;
      if (said !== "ready") throw new Error(said);
      return true;
    })().catch((e) => {
      log.warn("强力降噪不可用", e);
      return false;
    });
    return this.denoiser;
  }

  /**
   * 打开（或按新设置重新打开）麦克风。失败时仍可以只听不说。
   * 必须一个一个来：同一个麦克风还开着时再开一次，浏览器会沿用旧的降噪和回声消除设置。
   */
  openMic() {
    const request = ++this.micRequest;
    this.micQueue = this.micQueue.catch(() => {}).then(() => (request === this.micRequest ? this.reopenMic(request) : undefined));
    return this.micQueue;
  }

  private async reopenMic(request: number) {
    const s = settings.get();
    const strong = s.noise === "strong" && (await this.loadDenoiser());
    // 两套降噪叠在一起会损伤人声，用了强力的就关掉浏览器自带的
    const builtIn = s.noise !== "off" && !strong;
    const constraints = (deviceId?: string): MediaStreamConstraints => ({
      audio: {
        ...(deviceId ? { deviceId: { exact: deviceId } } : {}),
        channelCount: 1,
        echoCancellation: s.echoCancel,
        noiseSuppression: builtIn,
        // 不写的话浏览器默认会开：它把噪声和旁人的声音一起放大，还会改动系统里的麦克风音量
        autoGainControl: false,
      },
    });
    this.micNode?.disconnect();
    this.micNode = null;
    this.mic?.getTracks().forEach((t) => t.stop());
    this.mic = null;
    let stream: MediaStream | null = null;
    this.micBusy = this.micAstray = false;
    try {
      stream = await navigator.mediaDevices.getUserMedia(constraints(s.micId)).catch((e) => {
        // 上次选的麦克风拔掉了，就用默认的，等它回来再换回去
        if (s.micId && (e.name === "OverconstrainedError" || e.name === "NotFoundError")) {
          this.micAstray = true;
          return navigator.mediaDevices.getUserMedia(constraints());
        }
        throw e;
      });
      this.micError = null;
    } catch (e) {
      const name = (e as DOMException).name;
      log.warn("麦克风打不开", e);
      this.micBusy = name !== "NotFoundError" && name !== "NotAllowedError";
      this.micError =
        name === "NotFoundError"
          ? "没有找到麦克风"
          : name === "NotAllowedError"
            ? "麦克风被系统禁用了，请在 Windows 设置 › 隐私 › 麦克风里允许桌面应用使用"
            : "麦克风打不开，可能正被其他程序独占";
    }
    if (request !== this.micRequest || this.ctx.state === "closed") {
      stream?.getTracks().forEach((t) => t.stop());
      return;
    }
    this.mic = stream;
    // 电脑睡眠、声卡重置或拔掉耳机时，系统会把麦克风断开。不重新打开的话，自己看不出来，别人却听不到
    stream?.getAudioTracks()[0].addEventListener("ended", () => this.mic === stream && this.onMicLost());
    this.micNode = stream && this.ctx.createMediaStreamSource(stream);
    this.tune({ denoise: strong });
    this.micNode?.connect(this.entry);
  }

  setMicGain(percent: number) {
    this.gain = percent / 100;
    if (this.chain) this.tune({ gain: this.gain });
    else this.ramp(this.entry, this.gain);
  }

  /** 是否把麦克风声音发出去（静音、按键说话都用它）。 */
  setTransmitting(on: boolean) {
    this.transmitting = on;
    this.ramp(this.gate, on ? 1 : 0);
    // 没在说话就不用处理，省下降噪的开销
    this.tune({ active: on || this.previewing });
    clearTimeout(this.hangUp);
    if (on) this.setSending(true);
    else this.hangUp = window.setTimeout(() => this.setSending(false), HANG_UP);
  }

  /** 静音时连编码也停掉。连接还在，恢复时立刻就能说话。 */
  private setSending(on: boolean) {
    if (this.sending === on) return;
    this.sending = on;
    this.peers.forEach((p) => void this.feed(p));
  }

  private feed(p: Peer) {
    return p.sender.replaceTrack(this.sending ? this.uplink.stream.getAudioTracks()[0] : null).catch(() => {});
  }

  setDeafened(on: boolean) {
    this.ramp(this.master, on ? 0 : 1);
  }

  setVolume(id: number, percent: number) {
    const p = this.peers.get(id);
    if (!p) return;
    p.volume = percent;
    this.ramp(p.gain, percent / 100);
  }

  /** 选的那个不在就用默认的。 */
  async setSpeaker(deviceId: string) {
    const ctx = this.ctx as AudioContext & { sinkId?: string; setSinkId?: (id: string) => Promise<void> };
    if (ctx.state === "closed" || ctx.sinkId === deviceId) return;
    await ctx.setSinkId?.(deviceId).catch(() => ctx.setSinkId?.("").catch(() => {}));
  }

  /** 插拔设备以后看一下：选的那个被拔掉了就先用默认的，它回来了再换回去。 */
  async checkSpeaker(deviceId: string) {
    if (deviceId) await this.setSpeaker((await present("audiooutput", deviceId)) ? deviceId : "");
  }

  private ramp(node: GainNode, value: number) {
    // 直接跳变会有“啪”的一声
    node.gain.setTargetAtTime(value, this.ctx.currentTime, 0.015);
  }

  /** 最近约 40 毫秒声音的平均能量。 */
  power(id: number): number {
    const node = id === this.selfId ? this.micMeter : this.peers.get(id)?.meter;
    if (!node) return 0;
    node.getFloatTimeDomainData(this.samples);
    let sum = 0;
    for (const x of this.samples) sum += x * x;
    return sum / this.samples.length;
  }

  /** 提示音：自己进房、别人进出、收到消息、切换静音。 */
  chime(kind: "enter" | "in" | "out" | "chat" | "mute" | "unmute") {
    const t = this.ctx.currentTime;
    const notes = { enter: [523, 659, 784, 1047], in: [523, 784], out: [784, 523], chat: [880], mute: [440, 330], unmute: [330, 440] };
    // 消息可能一条接一条，所以轻一些
    const loud = kind === "chat" ? 0.05 : 0.1;
    notes[kind].forEach((f, i) => {
      const o = this.ctx.createOscillator();
      const g = this.ctx.createGain();
      o.frequency.value = f;
      g.gain.setValueAtTime(0, t + i * 0.09);
      g.gain.linearRampToValueAtTime(loud, t + i * 0.09 + 0.01);
      g.gain.exponentialRampToValueAtTime(0.0005, t + i * 0.09 + 0.16);
      o.connect(g).connect(this.ctx.destination);
      o.start(t + i * 0.09);
      o.stop(t + i * 0.09 + 0.17);
    });
  }

  private route: RTCConfiguration = {};
  /** 在自建服务器上时，语音一律由它中转；局域网里直接连，不用设。之后新加的人才生效。 */
  setRelay(r: Relay | null) {
    this.route = r
      ? { iceTransportPolicy: "relay", iceServers: [{ urls: `turn:${r.host}:${r.port}?transport=udp`, username: r.user, credential: r.pass }] }
      : {};
  }

  add(id: number, volume: number) {
    if (this.peers.has(id)) return;
    const pc = new RTCPeerConnection({ bundlePolicy: "max-bundle", ...this.route });
    const gain = this.ctx.createGain();
    gain.gain.value = volume / 100;
    const meter = this.meter();
    gain.connect(this.master);
    // Chromium 只有在远端音轨接到播放元素后才会把数据送进 WebAudio，所以挂一个静音的
    const element = new Audio();
    element.muted = true;
    const control = pc.createDataChannel("control", { negotiated: true, id: 0 });
    control.onmessage = (e) => this.onControl(id, JSON.parse(e.data));
    // 必须用 addTrack：addTransceiver 加的音轨不会和对方的邀请配对，被呼叫的一方就发不出声音
    const sender = pc.addTrack(this.uplink.stream.getAudioTracks()[0], this.uplink.stream);
    preferRedundant(pc);
    const peer: Peer = { pc, sender, caller: this.selfId > id, gain, volume, meter, element, control, received: 0, lost: 0, retry: 0, tries: 0, offer: 0, asked: null, queue: Promise.resolve() };
    this.peers.set(id, peer);
    if (!this.sending) void this.feed(peer);
    pc.ontrack = ({ track }) => {
      const stream = new MediaStream([track]);
      element.srcObject = stream;
      void element.play().catch(() => {});
      const source = this.ctx.createMediaStreamSource(stream);
      source.connect(meter);
      source.connect(gain);
    };
    pc.onicecandidate = ({ candidate }) => candidate && this.send(id, { k: "ice", candidate: candidate.toJSON() });
    pc.onconnectionstatechange = () => {
      const s = pc.connectionState;
      if (s === "connected") {
        clearTimeout(peer.retry);
        peer.tries = 0;
        const params = sender.getParameters();
        for (const e of params.encodings) Object.assign(e, { maxBitrate: VOICE_BITRATE, networkPriority: "high" });
        void sender.setParameters(params).catch(() => {});
        return this.onLink(id, "ok");
      }
      if (s === "disconnected" || s === "failed") {
        this.onLink(id, "lost");
        // tries 不是零说明正在重新接，这时的 disconnected 只是开始试新线路，等它的结果。接连失败就隔久一点，电脑忙时别越试越忙
        if (peer.caller && (s === "failed" || !peer.tries)) this.later(id, peer, RETRY_AFTER * Math.min(peer.tries || 1, 2));
      }
    };
    this.onLink(id, "connecting");
    if (peer.caller) this.call(id, false);
  }

  /** 服务器断过一次，原来的中转可能已经没了。不等它超时，马上重新接；旧的还能用的话声音不会断。 */
  renew(id: number) {
    const p = this.peers.get(id);
    // 第一份邀请还没发出去的不用。几个人同时进来时，名单里已经有他，紧接着又会收到一次“他进来了”
    if (!p?.caller || (!p.tries && p.pc.connectionState === "new")) return;
    this.call(id, true, true);
  }

  /** 和同一个人的信令一件一件办。每一步都要等浏览器，交错起来两份邀请会互相打乱 */
  private inTurn(id: number, p: Peer, job: () => Promise<void>) {
    return (p.queue = p.queue.then(() => (this.peers.get(id) === p ? job() : undefined)));
  }

  /** 到时候还没连上就再试。各人错开，免得十几条连接总在同一刻一起重来 */
  private later(id: number, p: Peer, ms: number) {
    clearTimeout(p.retry);
    p.retry = window.setTimeout(() => this.call(id, true), ms * (1 + Math.random() / 2));
  }

  private call(id: number, restart: boolean, force = false) {
    const p = this.peers.get(id);
    if (!p) return;
    clearTimeout(p.retry);
    void this.inTurn(id, p, async () => {
      const { pc } = p;
      const connected = pc.connectionState === "connected";
      if (connected || force) p.tries = 0;
      if (connected && !force) return;
      try {
        // 上一份还没等到应答，就把它原样再发一遍。换一份新的，对方迟来的应答就作废了，网络慢时永远接不上
        if (!p.tries || pc.signalingState !== "have-local-offer") {
          await pc.setLocalDescription(await pc.createOffer({ iceRestart: restart }));
          p.offer = ++serial;
        }
        this.send(id, { k: "offer", sdp: pc.localDescription!.sdp, n: p.offer });
      } catch (e) {
        log.warn("无法发起语音连接", e);
      }
      p.tries++;
      // 对方一直没应答就再试
      this.later(id, p, RETRY_AFTER * 2);
    });
  }

  async signal(id: number, data: Numbered) {
    let p = this.peers.get(id);
    if (!p) return;
    if (data.k === "offer" || data.k === "answer") {
      const of = (sdp?: string) => sdp?.match(/a=fingerprint:\S+ (\S+)/)?.[1];
      const known = of(p.pc.remoteDescription?.sdp);
      if (known && known !== of(data.sdp)) {
        // 对方那边当我走过一次，已经另建了一条连接，和旧的这条对不上。我这边也重新建
        const { volume } = p;
        this.remove(id);
        this.add(id, volume);
        // 由我发起的话，add 里已经重新发出邀请，这份应答就不要了
        if (data.k === "answer") return;
        p = this.peers.get(id)!;
      }
    }
    await this.take(id, p, data);
  }

  private async take(id: number, p: Peer, data: Numbered) {
    if (data.k === "offer") p.asked = data;
    await this.inTurn(id, p, async () => {
      const { pc } = p;
      try {
        if (data.k === "offer") {
          await pc.setRemoteDescription({ type: "offer", sdp: tuneCodec(data.sdp) });
          await pc.setLocalDescription();
          // 旧版本不带编号，分不清答的是哪一份。这期间它又来了一份的话，这份就不答了，免得它配错
          if (data.n || p.asked === data) this.send(id, { k: "answer", sdp: pc.localDescription!.sdp, n: data.n });
        } else if (data.k === "answer") {
          // 答的是更早的一份就不要，两边的密码对不上。旧版本不带编号，只能照收
          if (pc.signalingState !== "have-local-offer" || (data.n ?? p.offer) !== p.offer) return;
          await pc.setRemoteDescription({ type: "answer", sdp: tuneCodec(data.sdp) });
          // 连不通时浏览器要十几秒才会说，也可能一直不说，所以等得比它久一些，再自己重来
          if (pc.connectionState !== "connected") this.later(id, p, RETRY_AFTER * 6);
        } else if (data.k === "ice") {
          // 作废的那一份带来的地址还会陆续到，不要。混进来的话浏览器会一直留着它，判断不出连接已经失败
          const ufrag = data.candidate.usernameFragment;
          const remote = pc.remoteDescription?.sdp;
          if (remote && (!ufrag || remote.includes(`a=ice-ufrag:${ufrag}\r`))) await pc.addIceCandidate(data.candidate);
        }
      } catch (e) {
        log.warn(`语音信令处理失败（${data.k}）`, e);
      }
    });
  }

  remove(id: number) {
    const p = this.peers.get(id);
    if (!p) return;
    this.peers.delete(id);
    clearTimeout(p.retry);
    p.pc.onconnectionstatechange = null;
    p.pc.close();
    p.element.srcObject = null;
    p.gain.disconnect();
  }

  close() {
    this.micRequest++;
    clearTimeout(this.hangUp);
    document.removeEventListener("pointerdown", this.wake);
    this.onControl = this.onLink = this.onMicLost = () => {};
    // 换房主途中大家都没连着房主，只能这样互相告别
    this.tellAll({ t: "bye" });
    this.mic?.getTracks().forEach((t) => t.stop());
    void this.ctx.close();
    setTimeout(() => [...this.peers.keys()].forEach((id) => this.remove(id)), FAREWELL);
  }
}
