# 开发

[返回首页](../README.md) · [使用指南](GUIDE.md) · [自建服务器](SERVER.md)

需要 Node.js、Rust（`stable-x86_64-pc-windows-gnu`）和 MSYS2 的 UCRT64 gcc。

```powershell
npm install
npm run tauri dev               # 开发模式
npx tauri build --no-bundle     # 生成 src-tauri/target/release/pixeltalkie.exe
cargo build --release --manifest-path server/Cargo.toml    # 生成服务端，网页取自 dist，所以要先做上一步
```

Linux 版服务端也在 Windows 上编译：先 `npm run build`，再运行 `bash tools/linux.sh`，要准备的东西写在这个文件开头。在 Linux 上可以直接用 `cargo build --release`，需要 C 编译器，把 `core`、`server`、`dist` 三个文件夹放在一起。

Rust 要用较新的稳定版，1.101 确认可用：编译设置里的 `trim-paths` 旧版本不认识。

ARM64 版用 `npm run build` 和 `bash tools/arm64.sh`（在 Git Bash 里运行）生成，结果在 `src-tauri/target-arm64/`。需要先运行 `rustup target add aarch64-pc-windows-gnullvm`，再把 [llvm-mingw](https://github.com/mstorsjo/llvm-mingw/releases) 的 `ucrt-x86_64` 压缩包解压到 `tools/`。

程序都编译好以后，运行 `python tools/pack.py`，在 `release/版本号/` 里生成要发布的文件：Windows 各一个 exe，Linux 一个压缩包。只要其中一个就写上名字，例如 `python tools/pack.py linux`。发布时把这几个文件原样放到发布页上，名字不要改，README 里的下载链接靠它们。增减或升级依赖后，运行 `node tools/licenses.mjs` 更新许可清单。

| 位置 | 内容 |
| --- | --- |
| `core/src/room.rs` | 房间服务、密码校验、聊天记录、转发连接信息 |
| `core/src/web.rs` | 给浏览器提供网页版，含自签证书 |
| `core/src/journal.rs` | 日志文件：遮掉 IP 和用户文件夹，写满换新 |
| `core/src/rate.rs` | 共享画面发多快、每个包多大，看出线路是不是堵了，软件和服务端都用它 |
| `server/src/main.rs` | 服务端：读配置、启动房间 |
| `server/src/turn.rs` | 服务端：转发语音（标准 TURN 协议的一小部分） |
| `server/src/media.rs` | 服务端：收一份共享画面，分给每位观众 |
| `src-tauri/src/tunnel.rs` | 软件连接服务器用的加密通道 |
| `src-tauri/src/discovery.rs` | 自动发现房间、识别虚拟网卡 |
| `src-tauri/src/share/` | 抓屏、显卡编码、录制电脑声音、分发给观众 |
| `src-tauri/src/hotkey.rs` | 全局快捷键 |
| `src-tauri/src/loader.rs` | 让 WebView2 加载器并进 exe，不用另带 dll |
| `src-tauri/src/tray.rs`、`single.rs` | 托盘图标；保证只开一个 |
| `src/lib/voice.ts` | 语音连接、音量 |
| `public/voice.js` | 对麦克风声音的全部处理：降噪、人声增强、声音够大才发送 |
| `src/lib/loudness.ts` | 把声音强弱换算成平稳的音量条和“正在说话” |
| `denoise/` | 降噪模型的源代码。改动后运行 `npm install --no-save @yowasp/clang` 和 `node denoise/build.mjs` 重新生成 `public/denoise.wasm` |
| `src/lib/session.ts` | 把以上功能串起来，包括重连和房主交接。界面只和它打交道 |
| `src/lib/lang.ts`、`en.ts` | 切换语言。代码里直接写中文，英文在 `en.ts` 里按中文原句查 |
| `src/ui/` | 界面。头像的图样在 `faces.ts`，照着里面的格式写 14 行字就能加一个；图标在 `icons.tsx` |
| `src/lib/pixel.ts` | 按显示器缩放比例算出字号和边框，保证每个像素点都对齐屏幕 |
| `server/linux/` | Linux 版的安装脚本和系统服务配置 |
| `docs/` | 文档，`docs/images` 是 README 里的图 |

## 界面文字

代码里写中文：`t("离开房间")`，再到 `src/lib/en.ts` 加上同一句的英文，漏了会编译不过。带数字或名字的写成 `t("{n} 人在线", { n })`。
后端报错也只写中文，界面显示时用 `say()` 换成英文，所以新加的报错要在 `en.ts` 的 `spoken` 里补一条。这一部分编译器查不出来。

## 断线和换房主

局域网房间没有固定的服务器，规则都在 `src/lib/session.ts`：

- 房主走了，留下的人按进房间的先后排队，第一个能开房间的人接任，房间编号不变，其他人去找他。
- 房主是掉线、不是自己离开的话，接任的人会接着找他 30 分钟。他的房间还在，就带着大家搬回去。
- 房主的电脑睡了一觉，醒来时先连回自己的房间，再按下面的规则合到一起。真去了别人那里，就把自己的关掉。
- 两个人都接任了：进房间早的那位说了算，另一位带着自己这边的人搬过去，连不上就反过来请他过来。接任后一直没人进得来的那位也会搬走。
- 搬家时先连上对方、告诉大家去哪里，再关自己的房间，中间不会两头落空。

改这里之前想清楚两边同时断网、只有一个方向能连通的情况。

## 测试

```powershell
cargo test --manifest-path core/Cargo.toml
cargo test --manifest-path server/Cargo.toml
cargo test --manifest-path src-tauri/Cargo.toml
cargo test --manifest-path src-tauri/Cargo.toml -- --ignored a_still_window    # 真的抓一个窗口来编码，要有显卡编码器
```
