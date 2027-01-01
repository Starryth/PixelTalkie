//! 全局快捷键：在后台查询按键状态，不拦截按键，所以游戏里照样能用同一个键。

use std::{sync::Mutex, time::Duration};

use serde::Deserialize;
use serde_json::json;
use tauri::{AppHandle, Emitter};
use windows::Win32::UI::Input::KeyboardAndMouse::GetAsyncKeyState;

/// 一个按键，可以带组合键。
#[derive(Clone, Copy, Deserialize, PartialEq)]
pub struct Key {
    code: u16,
    #[serde(default)]
    ctrl: bool,
    #[serde(default)]
    alt: bool,
    #[serde(default)]
    shift: bool,
}

#[derive(Clone, Copy, Default, Deserialize)]
pub struct Keys {
    /// 按住说话
    talk: Option<Key>,
    /// 按一下切换麦克风
    mute: Option<Key>,
    /// 按一下切换全部声音
    deafen: Option<Key>,
}

/// 告诉页面时用的名字，顺序和 Watch 里一样
const NAMES: [&str; 3] = ["talk", "mute", "deafen"];

static KEYS: Mutex<Keys> = Mutex::new(Keys { talk: None, mute: None, deafen: None });

pub fn set(keys: Keys) {
    *KEYS.lock().unwrap() = keys;
}

fn down(code: u16) -> bool {
    (1..=254).contains(&code) && unsafe { GetAsyncKeyState(code as i32) } as u16 & 0x8000 != 0
}

impl Key {
    /// 带了几个修饰键
    fn extras(self) -> u32 {
        self.ctrl as u32 + self.alt as u32 + self.shift as u32
    }

    /// 要求的修饰键都按着。多按了别的也算，游戏里常常正按着 Ctrl 或 Shift
    fn fits(self, down: impl Fn(u16) -> bool) -> bool {
        (!self.ctrl || down(0x11)) && (!self.alt || down(0x12)) && (!self.shift || down(0x10))
    }
}

/// 记着每个快捷键按没按下。
#[derive(Default)]
struct Watch {
    keys: [Option<Key>; 3],
    /// 主键按着
    held: [bool; 3],
    /// 正算作按下
    on: [bool; 3],
}

impl Watch {
    /// 看一次键盘，返回有变化的：第几个、是按下还是松开。
    /// 只在主键刚按下的那一刻决定是哪一个：F9 和 Ctrl+F9 都设了的话，按 Ctrl+F9 只算后一个。
    fn look(&mut self, keys: [Option<Key>; 3], down: impl Fn(u16) -> bool) -> Vec<(usize, bool)> {
        let held = keys.map(|k| k.is_some_and(|k| down(k.code)));
        if keys != self.keys {
            // 刚换了按键，手可能还按在新的键上，那不算
            *self = Watch { keys, held, on: [false; 3] };
            return Vec::new();
        }
        let mut changes = Vec::new();
        for i in 0..keys.len() {
            let Some(key) = keys[i] else { continue };
            let better = |k: Key| k.code == key.code && k.extras() > key.extras() && k.fits(&down);
            let start = !self.held[i] && key.fits(&down) && !keys.into_iter().flatten().any(better);
            let now = held[i] && (self.on[i] || start);
            if now != self.on[i] {
                changes.push((i, now));
            }
            self.on[i] = now;
        }
        self.held = held;
        changes
    }
}

pub fn watch(app: AppHandle) {
    std::thread::Builder::new()
        .name("hotkey".into())
        .spawn(move || {
            let mut watch = Watch::default();
            loop {
                let k = *KEYS.lock().unwrap();
                let keys = [k.talk, k.mute, k.deafen];
                for (i, now) in watch.look(keys, down) {
                    // 切换类的快捷键只在按下时触发
                    if now || i == 0 {
                        let _ = app.emit("hotkey", json!({"name": NAMES[i], "down": now}));
                    }
                }
                // 按住说话要跟手；只是切换开关的话，人按一下至少有几十毫秒，不必查得那么勤
                let pause = if k.talk.is_some() { 10 } else if keys.iter().any(Option::is_some) { 25 } else { 200 };
                std::thread::sleep(Duration::from_millis(pause));
            }
        })
        .expect("spawn hotkey thread");
}

#[cfg(test)]
mod tests {
    use super::*;

    const F9: u16 = 0x78;
    const CTRL: u16 = 0x11;

    fn key(code: u16, ctrl: bool) -> Option<Key> {
        Some(Key { code, ctrl, alt: false, shift: false })
    }

    /// 依次按着这些键，返回每一步的变化
    fn press(w: &mut Watch, keys: [Option<Key>; 3], steps: &[&[u16]]) -> Vec<Vec<(usize, bool)>> {
        steps.iter().map(|held| w.look(keys, |c| held.contains(&c))).collect()
    }

    #[test]
    fn the_longer_combination_wins() {
        let keys = [None, key(F9, false), key(F9, true)];
        let mut w = Watch::default();
        assert_eq!(press(&mut w, keys, &[&[], &[F9], &[F9], &[]]), [vec![], vec![(1, true)], vec![], vec![(1, false)]]);
        // 先后松开时，也不会多出一个 F9
        assert_eq!(press(&mut w, keys, &[&[CTRL], &[CTRL, F9], &[F9], &[]]), [vec![], vec![(2, true)], vec![], vec![(2, false)]]);
        // 按着 F9 再按 Ctrl，不算按了 Ctrl+F9
        assert_eq!(press(&mut w, keys, &[&[F9], &[F9, CTRL], &[]]), [vec![(1, true)], vec![], vec![(1, false)]]);
    }

    #[test]
    fn other_keys_do_not_get_in_the_way() {
        // 游戏里正按着 Ctrl，F9 照样有效
        let mut w = Watch::default();
        let keys = [key(5, false), key(F9, false), None];
        assert_eq!(press(&mut w, keys, &[&[CTRL], &[CTRL, F9], &[CTRL, F9, 5], &[F9]])[1..], [vec![(1, true)], vec![(0, true)], vec![(0, false)]]);
    }

    #[test]
    fn the_press_that_sets_a_key_does_not_count() {
        let mut w = Watch::default();
        press(&mut w, [None; 3], &[&[F9]]);
        let keys = [None, key(F9, false), None];
        assert_eq!(press(&mut w, keys, &[&[F9], &[F9], &[], &[F9]]), [vec![], vec![], vec![], vec![(1, true)]]);
    }
}
