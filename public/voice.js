// 麦克风处理链，跑在音频线程里：
// 降噪 → 去掉低频轰鸣、提一点清晰度 → 把音量拉平 → 麦克风音量 → 防爆音 → 语音感应
// 输出 0 是要发出去的声音；输出 1 不经过语音感应，用来画电平条
const FRAME = 480;
const db = (power) => 10 * Math.log10(power + 1e-10);
const amp = (d) => 10 ** (d / 20);

/** 双二阶滤波器，系数来自常用的 Audio EQ Cookbook。 */
class Biquad {
  constructor(kind, freq, q, gain = 0) {
    const w = (2 * Math.PI * freq) / sampleRate;
    const c = Math.cos(w);
    const s = Math.sin(w) / (2 * q);
    const a = amp(gain / 2);
    const [b0, b1, b2, a0, a1, a2] =
      kind === "highpass" ? [(1 + c) / 2, -1 - c, (1 + c) / 2, 1 + s, -2 * c, 1 - s] : [1 + s * a, -2 * c, 1 - s * a, 1 + s / a, -2 * c, 1 - s / a];
    this.k = [b0 / a0, b1 / a0, b2 / a0, a1 / a0, a2 / a0];
    this.z1 = this.z2 = 0;
  }
  run(x, n) {
    const [b0, b1, b2, a1, a2] = this.k;
    let { z1, z2 } = this;
    for (let i = 0; i < n; i++) {
      const v = x[i];
      const y = b0 * v + z1;
      z1 = b1 * v - a1 * y + z2;
      z2 = b2 * v - a2 * y;
      x[i] = y;
    }
    // 极小的数会让处理器变慢
    this.z1 = Math.abs(z1) < 1e-20 ? 0 : z1;
    this.z2 = Math.abs(z2) < 1e-20 ? 0 : z2;
  }
}

/** RNNoise，每次处理 480 个采样（10 毫秒），顺便给出这一段是不是人声。 */
class Denoiser {
  constructor(wasm, model) {
    const { exports } = new WebAssembly.Instance(new WebAssembly.Module(wasm), {});
    exports._initialize?.();
    const size = model.byteLength;
    const at = exports.alloc(size);
    new Uint8Array(exports.memory.buffer).set(new Uint8Array(model), at);
    this.state = exports.create(at, size);
    // 已经抄进去了，原件有三兆多，立刻还回去
    model.transfer?.(0);
    if (!this.state) throw new Error("降噪模型不匹配");
    this.exports = exports;
    this.at = exports.buffer();
    this.voice = 1;
    this.room = [0, 0];
    this.still = 0;
    this.last = this.low = 0;
    this.recent = [0, 1, 2].map(() => new Float32Array(FRAME));
  }

  /**
   * 半秒没有人声、也没有动静，就先不算了，直接输出安静。
   * 一有动静，马上把前 30 毫秒补算一遍再接着算。降噪的输出本来就晚 20 毫秒，所以开头的字不会丢
   */
  run(x) {
    // 两种听法：相邻采样的差对轻声的辅音敏感；去掉 120 赫兹以下的声音对低沉的字头敏感，又不会被风扇的低频起伏骗到
    let high = 0;
    let mid = 0;
    let { last, low } = this;
    for (let i = 0; i < FRAME; i++) {
      const d = x[i] - last;
      last = x[i];
      low = 0.9845 * (low + d);
      high += d * d;
      mid += low * low;
    }
    [this.last, this.low] = [last, Math.abs(low) < 1e-20 ? 0 : low];
    const stir = [high, mid].map((sum, i) => {
      const level = db(sum / FRAME);
      const heard = level > this.room[i] + 3 && level > -90;
      this.room[i] = Math.min(level, this.room[i] + 0.03);
      return heard;
    });
    this.still = stir[0] || stir[1] || this.voice > 0.1 ? 0 : this.still + 1;
    if (this.still > 50) {
      const oldest = this.recent.shift();
      oldest.set(x);
      this.recent.push(oldest);
      this.dozing = true;
      x.fill(0);
      return 0;
    }
    if (this.dozing) {
      this.dozing = false;
      for (const r of this.recent) this.compute(r);
    }
    return (this.voice = this.compute(x));
  }

  compute(x) {
    const heap = new Float32Array(this.exports.memory.buffer, this.at, FRAME);
    heap.set(x);
    const voice = this.exports.process(this.state);
    x.set(heap);
    return voice;
  }
}

/** 慢慢把每个人的说话声调到差不多响。只在有人声时调整，安静时不会把噪声越放越大。 */
class Leveler {
  constructor() {
    this.speech = -26;
    this.floor = -70;
    this.heard = 0;
    this.gain = 0;
  }
  /** voice：降噪给出的人声把握；没有降噪时为 null，靠响度和底噪的差别判断。返回这一段结束时的增益（分贝） */
  next(level, voice, secs) {
    const { floor } = this;
    this.floor = level < floor ? floor + (level - floor) * Math.min(1, secs / 0.1) : Math.min(-35, floor + 3 * secs);
    if (level > -55 && (voice === null ? level > floor + 14 : voice > 0.6)) {
      // 刚开口时学得快，之后放慢；往响的方向跟得快，往轻的方向跟得慢
      const fast = this.heard < 1.5;
      this.heard += secs;
      const tau = level > this.speech ? (fast ? 0.08 : 0.25) : fast ? 1 : 2.5;
      this.speech += (level - this.speech) * (1 - Math.exp(-secs / tau));
      let want = Math.min(20, Math.max(-12, TARGET - this.speech));
      if (voice === null) want = Math.min(want, Math.max(0, -52 - this.floor));
      this.gain += Math.min(12 * secs * (fast ? 3 : 1), Math.max(-30 * secs, want - this.gain));
    }
    return this.gain;
  }
}
const TARGET = -18;
const CEILING = 0.8;

class VoiceChain extends AudioWorkletProcessor {
  constructor() {
    super();
    this.set = { active: true, denoise: false, enhance: true, level: true, gain: 1, threshold: null };
    this.denoiser = null;
    this.lowcut = new Biquad("highpass", 85, 0.707);
    // 压一点闷的部分，提一点咬字的部分
    this.mud = new Biquad("peak", 280, 0.9, -2.5);
    this.presence = new Biquad("peak", 3400, 0.8, 4);
    this.leveler = new Leveler();
    this.auto = 1;
    this.squeeze = 0;
    this.manual = 1;
    this.peak = 0;
    this.frame = new Float32Array(FRAME);
    this.filled = 0;
    this.ready = new Float32Array(FRAME);
    this.open = { power: 0, hold: 0, gain: 1 };
    this.tail = 0;
    this.port.onmessage = ({ data }) => {
      if (data.wasm) {
        try {
          this.denoiser ??= new Denoiser(data.wasm, data.model);
          this.port.postMessage("ready");
        } catch (e) {
          this.port.postMessage(String(e));
        }
      } else Object.assign(this.set, data);
    };
  }

  /** 降噪之后的部分，原地处理前 n 个采样。 */
  polish(x, n, voice) {
    const { set } = this;
    const secs = n / sampleRate;
    if (set.enhance) {
      this.lowcut.run(x, n);
      this.mud.run(x, n);
      this.presence.run(x, n);
    }
    let sum = 0;
    for (let i = 0; i < n; i++) sum += x[i] * x[i];
    const level = db(sum / n);
    const auto = set.level ? amp(this.leveler.next(level, voice, secs)) : 1;
    // 把突然拔高的音节压下来一些，轻的字就显得更清楚
    const over = set.enhance ? Math.max(0, level + 20 * Math.log10(auto) - (TARGET - 4)) * 0.4 : 0;
    const squeeze = this.squeeze + (over - this.squeeze) * (1 - Math.exp(-secs / (over > this.squeeze ? 0.008 : 0.12)));
    const from = this.auto * amp(-this.squeeze) * this.manual;
    const to = auto * amp(-squeeze) * set.gain;
    [this.auto, this.squeeze, this.manual] = [auto, squeeze, set.gain];
    const release = Math.exp(-1 / (0.06 * sampleRate));
    let { peak } = this;
    for (let i = 0; i < n; i++) {
      const v = x[i] * (from + ((to - from) * (i + 1)) / n);
      peak = Math.max(Math.abs(v), peak * release);
      x[i] = peak > CEILING ? (v * CEILING) / peak : v;
    }
    this.peak = peak < 1e-6 ? 0 : peak;
  }

  /** 语音感应：声音够大才放行，开头的字不会被吃掉。 */
  gate(x, y, n) {
    const { open } = this;
    const { threshold } = this.set;
    let sum = 0;
    for (let i = 0; i < n; i++) sum += x[i] * x[i];
    open.power = Math.max(sum / n, open.power * 0.9);
    // 说话间的短停顿不切断：放行后至少保持 350 毫秒
    if (threshold === null || db(open.power) >= threshold) open.hold = 0.35 * sampleRate;
    else open.hold -= n;
    const target = open.hold > 0 ? 1 : 0;
    // 打开要快（约 3 毫秒），关闭要缓（约 80 毫秒）
    const step = target > open.gain ? 1 / (0.003 * sampleRate) : -1 / (0.08 * sampleRate);
    for (let i = 0; i < n; i++) {
      if (open.gain !== target) open.gain = Math.min(1, Math.max(0, open.gain + step));
      y[i] = x[i] * open.gain;
    }
  }

  process([input], [[out], [tap]]) {
    const n = out.length;
    // 直接在输出缓冲里加工，不用另外开内存
    const y = tap;
    // 没在说话（静音、没按说话键）时什么都不算。先送一小段安静，免得下次开口带出上次的尾音
    if (input[0] && this.set.active) this.tail = 0.06 * sampleRate;
    else if ((this.tail -= n) <= 0) return true;
    const x = this.set.active ? input[0] : undefined;
    if (this.set.denoise && this.denoiser && n === FRAME && !this.filled) {
      // 每次正好 10 毫秒，不用攒，少一段延迟
      if (x) y.set(x);
      this.polish(y, n, this.denoiser.run(y));
    } else if (this.set.denoise && this.denoiser) {
      // 攒够 480 个采样处理一次；ready 里是上一次的结果，正好一边读一边写
      for (let i = 0; i < n; i++) {
        y[i] = this.ready[this.filled];
        this.frame[this.filled] = x ? x[i] : 0;
        if (++this.filled === FRAME) {
          const voice = this.denoiser.run(this.frame);
          this.polish(this.frame, FRAME, voice);
          [this.frame, this.ready] = [this.ready, this.frame];
          this.filled = 0;
        }
      }
    } else {
      if (x) y.set(x);
      this.polish(y, n, null);
    }
    this.gate(y, out, n);
    return true;
  }
}
registerProcessor("voice", VoiceChain);
