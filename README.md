<div align="center">

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/images/logo-dark.svg">
  <img src="docs/images/logo-light.svg" width="324" alt="PixelTalkie">
</picture>

### 给好友开黑用的像素风语音软件：不用注册，能P2P直连，支持自建服务器

<p>
  <a href="../../releases/tag/v0.9.6"><img src="https://img.shields.io/badge/Release-v0.9.6-f2ad22?style=flat-square" alt="Release v0.9.6"></a>
  <img src="https://img.shields.io/badge/App-Windows_x64_%7C_ARM64-475569?style=flat-square" alt="软件：Windows x64 和 ARM64">
  <img src="https://img.shields.io/badge/Server-Windows_%7C_Linux_x86__64-475569?style=flat-square" alt="服务端：Windows 和 Linux x86_64">
  <img src="https://img.shields.io/badge/Built_with-Rust_%2B_Tauri-0f172a?style=flat-square" alt="用 Rust 和 Tauri 编写">
  <a href="LICENSE"><img src="https://img.shields.io/badge/License-MIT-16a34a?style=flat-square" alt="MIT 许可证"></a>
</p>

<p>
  <strong>简体中文</strong> · <a href="docs/i18n/README.en.md">English</a>
</p>

<p>
  <a href="#功能"><strong>功能</strong></a> ·
  <a href="#下载">下载</a> ·
  <a href="#快速开始">快速开始</a> ·
  <a href="#自建服务器">自建服务器</a> ·
  <a href="#文档">文档</a> ·
  <a href="#参与">参与</a> ·
  <a href="#许可和说明">许可</a>
</p>

</div>

---

**PixelTalkie** 是一款 MIT 开源的 Windows 语音软件，用来和几个朋友边打游戏边说话、聊天、共享屏幕。它没有账号，也没有中心服务器：大家在同一个**局域网或虚拟局域网**里就能直接互连，也可以把服务端部署到**自己的服务器**上。一个房间最多 16 人。

> **🎮 只想马上和朋友说上话？** 每人[下载](#下载)解压后运行 `pixeltalkie.exe`，连到同一个局域网，或者用同一款组网软件加入同一个网络。然后一个人点“创建并进入”，其他人在“附近的房间”里点“加入”。

<p align="center">
  <img src="docs/images/watch-zh.png" width="100%" alt="PixelTalkie 深色界面：五个人在房间里，正在看其中一人共享的游戏画面">
</p>

## 功能

- **不用注册，两种连法**：直连时数据在朋友之间互传，房间会自动出现在大厅里；自建服务器时大家只要填地址和密码，不用装组网软件。同一个软件随时切换。
- **屏幕共享**：用显卡编码 H.264，再把同一份画面发给所有观众，人多了也不多占显卡。最高 4k 120 帧，码率 1 到 50 Mbps 可调，会按分辨率和帧率给出推荐值；默认的动态码率在网速不够时自动降低，之后再升回来。
- **共享带声音，不带回声**：共享整个屏幕时，带上电脑的声音，但不含队友的说话声；共享单个窗口时，只带那个程序的声音。
- **嘈杂环境也听得清**：三档降噪能去掉键盘、鼠标和风扇声，还有人声增强和自动音量。可以一直开麦、声音够大才发送，或者按键说话，快捷键在游戏里同样有效。
- **像素掌机界面**：54 个像素头像，说话时会张嘴，静音时戴口罩。支持深浅色、中英文和游戏内悬浮窗。
- **房主走了也不散**：房主离开或掉线时，房间自动交给下一位，聊天记录保留；断线后自动重连。
- **免安装，一个文件**：只有一个 exe，双击就能用。没有广告，不收集数据，日志只存在自己的电脑上。

<table>
  <tr>
    <td width="50%"><img src="docs/images/lobby-zh.png" alt="大厅：附近的房间会自动出现"></td>
    <td width="50%"><img src="docs/images/room-zh.png" alt="房间：每个人一张卡片，能单独调音量"></td>
  </tr>
  <tr>
    <td align="center">大厅：附近的房间自动出现</td>
    <td align="center">房间：每个人的音量单独调</td>
  </tr>
</table>

---

## 下载

当前版本 `v0.9.6`，全部文件在 [Releases](../../releases)。

| 平台 | 用途 | 下载 | 说明 |
| :--- | :--- | :--- | :--- |
| **Windows (`x64`)** | 软件 | [`PixelTalkie-0.9.6.zip`](../../releases/download/v0.9.6/PixelTalkie-0.9.6.zip) | 大多数电脑选这个，解压后运行 `pixeltalkie.exe` |
| **Windows (`arm64`)** | 软件 | [`PixelTalkie-0.9.6-arm64.zip`](../../releases/download/v0.9.6/PixelTalkie-0.9.6-arm64.zip) | 高通骁龙这类 ARM 电脑用 |
| **Windows (`x64`)** | 服务端 | [`PixelTalkie-Server-0.9.6.zip`](../../releases/download/v0.9.6/PixelTalkie-Server-0.9.6.zip) | 解压后运行 `pixeltalkie-server.exe`，窗口里会显示密码 |
| **Linux (`x86_64`)** | 服务端 | [`PixelTalkie-Server-0.9.6-linux.tar.gz`](../../releases/download/v0.9.6/PixelTalkie-Server-0.9.6-linux.tar.gz) | 需要 systemd，一条命令安装，开机自动运行 |

> **第一次运行时**，Windows 可能提示“已保护你的电脑”，因为程序没有购买代码签名。确认是从这里下载的，再点“更多信息”里的“仍要运行”。界面需要系统里的 WebView2（Windows 11 自带）；共享屏幕需要支持 H.264 硬件编码的 NVIDIA、AMD、Intel 或高通显卡。

<details>
<summary><strong>从源代码编译</strong></summary>

需要 Node.js、较新的 Rust（`stable-x86_64-pc-windows-gnu`）和 MSYS2 的 UCRT64 gcc。

```powershell
npm install
npx tauri build --no-bundle                                 # 软件：src-tauri/target/release/pixeltalkie.exe
cargo build --release --manifest-path server/Cargo.toml     # 服务端，要先做上一步
```

ARM64 版、Linux 版和打包的方法见[开发文档](docs/DEVELOPMENT.md)。

</details>

---

## 快速开始

1. **连到同一个网络**：在同一个局域网里最简单；不在一起的话，每人装同一款组网软件，例如 Radmin VPN 或 Tailscale，加入同一个网络。
2. **一个人开房间**：填昵称，点“创建并进入”。Windows 防火墙询问时，“专用网络”和“公用网络”**都要勾上**再允许，否则朋友连不进来。
3. **其他人加入**：在“附近的房间”里点“加入”。房间没有自动出现时，让房主把房间里显示的地址发过来，填到“房主的地址”。
4. **不想装软件的朋友**：房主点“用浏览器加入”，把网址发给他。网页版能说话、聊天、看共享。

<details>
<summary><strong>共享屏幕选多少码率合适</strong></summary>

选好分辨率和帧率后，软件会自动填上推荐码率。码率越高画面越清楚，也越占上传带宽；直连时，每多一位观众就多占一份。

| 分辨率和帧率 | 推荐码率 |
| :--- | :--- |
| 720p 60 帧 | 5 Mbps |
| **1080p 30 帧（默认）** | **6.5 Mbps** |
| 1080p 60 帧 | 10 Mbps |
| 1440p 60 帧 | 16 Mbps |
| 2160p 60 帧 | 30.5 Mbps |

</details>

---

## 自建服务器

服务端是一个一直开着的房间，放在有公网 IPv4 的电脑或云服务器上。朋友在大厅选“服务器”，填地址和密码就能进，共享的人也只需要上传一份画面。

**Windows**：解压后运行 `pixeltalkie-server.exe`，窗口开着，服务器就开着。

**Linux**：

```bash
tar xzf PixelTalkie-Server-0.9.6-linux.tar.gz
cd PixelTalkie-Server
sudo sh install.sh      # 装好后显示随机密码；再运行一次新版的就是更新
```

然后在云服务器的安全组，或者家里的路由器上放行：

| 协议 | 端口 | 用途 |
| :--- | :--- | :--- |
| TCP | `47800` | 进房间、聊天、网页版 |
| UDP | `47800` | 语音 |
| UDP | `47801` | 共享画面 |

<details>
<summary><strong>需要多少带宽</strong></summary>

按默认的 1080p 30 帧、6.5 Mbps 估算服务器的上传：

| 用法 | 服务器上传 |
| :--- | :--- |
| 4 个人只说话 | 约 1 到 2 Mbps |
| 1 人共享，3 人看 | 约 21 Mbps |
| 1 人共享，15 人看 | 约 100 Mbps |

服务器只转发、不重新编码，对 CPU 和内存要求很低，也不需要显卡。Linux 版在 Debian 13 虚拟机里测试过，大流量的共享还没有在真实的 Linux 服务器上测过。

</details>

---

## 文档

| 主题 | 内容 | 链接 |
| :--- | :--- | :--- |
| **使用指南** | 开房间、浏览器加入、降噪、共享屏幕、快捷键、托盘、导出日志、端口 | [docs/GUIDE.md](docs/GUIDE.md) |
| **自建服务器** | 服务器要求、Windows 和 Linux 安装、流量估算、谁能看到什么 | [docs/SERVER.md](docs/SERVER.md) |
| **开发** | 编译各个版本、代码结构、翻译界面文字、打包 | [docs/DEVELOPMENT.md](docs/DEVELOPMENT.md) |

---

## 参与

欢迎在 [Issues](../../issues) 里反馈问题和建议，也欢迎提交 Pull Request。

- **反馈问题**：说明软件版本和怎么重现，并附上错误日志：设置最下面的“错误日志”，点“导出”。日志里没有昵称、房间名、密码和聊天内容，IP 地址只留前两段。
- **改代码**：先看[开发文档](docs/DEVELOPMENT.md)。界面文字用中文写，英文放在 `src/lib/en.ts`，漏了会编译不过。
- **画头像**：照着 `src/ui/faces.ts` 里的格式写 14 行字，就能加一个新头像。

---

## 许可和说明

按 [MIT 许可证](LICENSE)发布。第三方代码、字体和图标见 [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md)，全部依赖和许可原文见 [THIRD_PARTY_LICENSES.txt](THIRD_PARTY_LICENSES.txt)。

- **谁能看到什么**：语音在成员之间加密，服务器只转发，听不到内容。共享画面和聊天在路上也是加密的，但会经过服务器处理，所以管理服务器的人在技术上能看到。请只用自己或信得过的朋友的服务器。
- **不提供组网服务**：本软件不含 VPN 或代理。不在同一个局域网时，要自己准备组网软件（例如Radmin VPN，Tailscale等）或服务器。
