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

static KEYS: Mutex<Keys> = Mutex::new(Keys { talk: None, mute: None, deafen: None });

pub fn set(keys: Keys) {
    *KEYS.lock().unwrap() = keys;
}

fn down(code: u16) -> bool {
    (1..=254).contains(&code) && unsafe { GetAsyncKeyState(code as i32) } as u16 & 0x8000 != 0
}

fn pressed(key: Option<Key>) -> bool {
    key.is_some_and(|k| down(k.code) && (!k.ctrl || down(0x11)) && (!k.alt || down(0x12)) && (!k.shift || down(0x10)))
}

pub fn watch(app: AppHandle) {
    std::thread::Builder::new()
        .name("hotkey".into())
        .spawn(move || {
            let mut was = [false; 3];
            loop {
                let k = *KEYS.lock().unwrap();
                let keys = [k.talk, k.mute, k.deafen];
                for (i, name) in ["talk", "mute", "deafen"].into_iter().enumerate() {
                    let now = pressed(keys[i]);
                    if now != was[i] {
                        was[i] = now;
                        // 切换类的快捷键只在按下时触发
                        if now || i == 0 {
                            let _ = app.emit("hotkey", json!({"name": name, "down": now}));
                        }
                    }
                }
                // 按住说话要跟手；只是切换开关的话，人按一下至少有几十毫秒，不必查得那么勤
                let pause = if k.talk.is_some() { 10 } else if keys.iter().any(Option::is_some) { 25 } else { 200 };
                std::thread::sleep(Duration::from_millis(pause));
            }
        })
        .expect("spawn hotkey thread");
}
