// 把声音的瞬时响度变成看着舒服、也能看懂的电平。
// 人说话时一个字一个字之间能差二三十分贝，照实画出来就是忽大忽小；这里按能量平滑，只跟着“这句话有多响”走

/** 电平条两端对应的分贝 */
const LOW = -50;
const HIGH = -10;
/** 语音感应的门槛和电平条用同一刻度 */
export const toDb = (level: number) => LOW + level * (HIGH - LOW);

const RISE = 0.09;
/** 字与字之间慢慢落，免得抖动；停顿超过 PAUSE 秒说明这句说完了，赶快归零 */
const FALL = 0.4;
const FALL_DONE = 0.05;
const PAUSE = 0.25;
/** 超过它亮起，低于它一小段时间后才熄灭 */
const SPEAK = 0.24;
const QUIET = 0.14;

export class Loudness {
  /** 0–1，直接用来画电平条 */
  shown = 0;
  speaking = false;
  private power = 0;
  private at = 0;
  private quiet = 0;

  /** power：最近一小段声音的平均能量；now：毫秒 */
  update(power: number, now: number) {
    const secs = Math.min(0.25, (now - this.at) / 1000);
    this.at = now;
    this.quiet = power < this.power * 0.06 ? this.quiet + secs : 0;
    const tau = power > this.power ? RISE : this.quiet > PAUSE ? FALL_DONE : FALL;
    this.power += (power - this.power) * (1 - Math.exp(-secs / tau));
    const target = Math.min(1, Math.max(0, (10 * Math.log10(this.power + 1e-10) - LOW) / (HIGH - LOW)));
    // 能量平滑后回落时分贝是匀速下降的，再过一道让起落都圆滑
    this.shown += (target - this.shown) * (1 - Math.exp(-secs / 0.08));
    if (this.shown < 0.004) this.shown = 0;
    this.speaking = this.shown > (this.speaking ? QUIET : SPEAK);
  }
}
