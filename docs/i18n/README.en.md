<div align="center">

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="../images/logo-dark.svg">
  <img src="../images/logo-light.svg" width="324" alt="PixelTalkie">
</picture>

### Pixel-Style Voice Chat for Gaming Friends: No Accounts, Direct or Self-Hosted

<p>
  <a href="../../../../releases/tag/v0.9.6"><img src="https://img.shields.io/badge/Release-v0.9.6-f2ad22?style=flat-square" alt="Release v0.9.6"></a>
  <img src="https://img.shields.io/badge/App-Windows_x64_%7C_ARM64-475569?style=flat-square" alt="App: Windows x64 and ARM64">
  <img src="https://img.shields.io/badge/Server-Windows_%7C_Linux_x86__64-475569?style=flat-square" alt="Server: Windows and Linux x86_64">
  <img src="https://img.shields.io/badge/Built_with-Rust_%2B_Tauri-0f172a?style=flat-square" alt="Built with Rust and Tauri">
  <a href="../../LICENSE"><img src="https://img.shields.io/badge/License-MIT-16a34a?style=flat-square" alt="MIT License"></a>
</p>

<p>
  <a href="../../README.md">简体中文</a> · <strong>English</strong>
</p>

<p>
  <a href="#features"><strong>Features</strong></a> ·
  <a href="#downloads">Downloads</a> ·
  <a href="#quick-start">Quick Start</a> ·
  <a href="#self-hosting">Self-Hosting</a> ·
  <a href="#documentation">Docs</a> ·
  <a href="#contributing">Contributing</a> ·
  <a href="#license-and-notes">License</a>
</p>

</div>

---

**PixelTalkie** is an MIT-licensed Windows voice app for talking, chatting and sharing your screen while you play with a few friends. It has no accounts and no central server: friends on the same **local or virtual network** connect to each other directly, or you can run the included server on **a machine of your own**. A room holds up to 16 people.

> **🎮 Just want to start talking?** Everyone [downloads](#downloads) and unzips the app, runs `pixeltalkie.exe`, and joins the same local network, or the same network in a VPN app of your choice. One person clicks “Create and enter”. Everyone else clicks “Join” under “Nearby rooms”.

<p align="center">
  <img src="../images/watch-en.png" width="100%" alt="PixelTalkie in dark mode: five people in a room, watching a game that one of them is sharing">
</p>

## Features

- **No sign-up, two ways to connect**: Peer to peer, data goes straight between friends and rooms show up in the lobby by themselves. With your own server, friends only need an address and a password, and nobody needs VPN software. One app does both.
- **Screen sharing that encodes only once**: Your graphics card encodes H.264 once and every viewer gets the same picture, so more viewers do not cost more GPU. Up to 2160p at 120 fps, from 1 to 50 Mbps, with a recommended bitrate for each resolution and frame rate. Adaptive bitrate is on by default: it steps down on a slow network and climbs back afterwards.
- **Shared sound without the echo**: Sharing a whole screen includes the computer's sound but leaves out your friends' voices. Sharing one window includes only that program's sound.
- **Clear voices in noisy rooms**: Three levels of noise reduction remove keyboard, mouse and fan noise, along with voice enhancement and automatic volume. Keep the mic open, send only when you speak, or use push to talk. Shortcuts work inside games too.
- **A handheld-console look**: 54 pixel avatars that open their mouths when you talk and wear a mask when you are muted. Light and dark themes, Chinese and English, and an in-game overlay.
- **The room survives its host**: When the host leaves or drops out, the room moves to the next person and keeps its chat. Lost connections come back by themselves.
- **One file, nothing to install**: A single exe. No ads, no data collection, and logs stay on your own computer.

<table>
  <tr>
    <td width="50%"><img src="../images/lobby-en.png" alt="Lobby: nearby rooms show up by themselves"></td>
    <td width="50%"><img src="../images/room-en.png" alt="Room: one card per person, each with its own volume"></td>
  </tr>
  <tr>
    <td align="center">Lobby: nearby rooms show up by themselves</td>
    <td align="center">Room: a separate volume for each person</td>
  </tr>
</table>

---

## Downloads

The current version is `v0.9.6`. All files are on [Releases](../../../../releases).

| Platform | What it is | Download | Notes |
| :--- | :--- | :--- | :--- |
| **Windows (`x64`)** | App | [`PixelTalkie-0.9.6.zip`](../../../../releases/download/v0.9.6/PixelTalkie-0.9.6.zip) | The right one for most computers. Unzip and run `pixeltalkie.exe` |
| **Windows (`arm64`)** | App | [`PixelTalkie-0.9.6-arm64.zip`](../../../../releases/download/v0.9.6/PixelTalkie-0.9.6-arm64.zip) | For ARM computers such as Snapdragon laptops. Not yet tried on real hardware |
| **Windows (`x64`)** | Server | [`PixelTalkie-Server-0.9.6.zip`](../../../../releases/download/v0.9.6/PixelTalkie-Server-0.9.6.zip) | Unzip and run `pixeltalkie-server.exe`. The password is shown in its window |
| **Linux (`x86_64`)** | Server | [`PixelTalkie-Server-0.9.6-linux.tar.gz`](../../../../releases/download/v0.9.6/PixelTalkie-Server-0.9.6-linux.tar.gz) | Needs systemd. One command installs it, and it starts with the system |

> **The first time you run it**, Windows may say “Windows protected your PC”, because the program is not code-signed. Make sure you downloaded it from here, then choose “More info” and “Run anyway”. The interface uses WebView2, which comes with Windows 11. Screen sharing needs an NVIDIA, AMD, Intel or Qualcomm graphics card with hardware H.264 encoding.

<details>
<summary><strong>Build from source</strong></summary>

You need Node.js, a recent Rust (`stable-x86_64-pc-windows-gnu`) and the UCRT64 gcc from MSYS2.

```powershell
npm install
npx tauri build --no-bundle                                 # App: src-tauri/target/release/pixeltalkie.exe
cargo build --release --manifest-path server/Cargo.toml     # Server. Run the previous step first
```

For the ARM64 and Linux builds and for packaging, see the [development guide](../DEVELOPMENT.md) (in Chinese).

</details>

---

## Quick Start

1. **Get on the same network**: The same local network is easiest. If you are apart, everyone installs the same VPN app, such as Radmin VPN or Tailscale, and joins the same network.
2. **One person starts a room**: Enter a name and click “Create and enter”. When Windows Firewall asks, tick **both private and public networks** before allowing it, or friends cannot get in.
3. **Everyone else joins**: Click “Join” under “Nearby rooms”. If the room does not show up, ask the host for the address shown in the room and enter it under “Host’s address”.
4. **Friends who don't want to install anything**: The host clicks “Join from a browser” and sends them the link. In a browser they can talk, chat and watch shared screens.

<details>
<summary><strong>Which bitrate should I use for sharing?</strong></summary>

The app fills in a recommended bitrate once you pick a resolution and frame rate. A higher bitrate looks sharper and uses more upload bandwidth. Peer to peer, each extra viewer needs one more copy.

| Resolution and frame rate | Recommended bitrate |
| :--- | :--- |
| 720p, 60 fps | 5 Mbps |
| **1080p, 30 fps (default)** | **6.5 Mbps** |
| 1080p, 60 fps | 10 Mbps |
| 1440p, 60 fps | 16 Mbps |
| 2160p, 60 fps | 30.5 Mbps |

</details>

---

## Self-Hosting

The server is a room that is always open. Run it on a computer or cloud server with a public IPv4 address. Friends choose “Server” in the lobby and enter the address and password, and whoever shares a screen only uploads one copy.

**Windows**: Unzip and run `pixeltalkie-server.exe`. The server runs as long as its window is open.

**Linux**:

```bash
tar xzf PixelTalkie-Server-0.9.6-linux.tar.gz
cd PixelTalkie-Server
sudo sh install.sh      # Shows a random password. Run it again from a newer package to update
```

Then open these ports in the cloud server's security group, or forward them on your router at home:

| Protocol | Port | Used for |
| :--- | :--- | :--- |
| TCP | `47800` | Joining, chat and the web page |
| UDP | `47800` | Voice |
| UDP | `47801` | Shared screens |

<details>
<summary><strong>How much bandwidth does it need?</strong></summary>

Estimated server upload at the default 1080p, 30 fps and 6.5 Mbps:

| What is going on | Server upload |
| :--- | :--- |
| 4 people talking | About 1 to 2 Mbps |
| 1 person sharing, 3 watching | About 21 Mbps |
| 1 person sharing, 15 watching | About 100 Mbps |

The server only forwards data and never re-encodes, so it needs little CPU and memory and no graphics card. The Linux version was tested in a Debian 13 virtual machine. High-traffic sharing has not been tested on a real Linux server yet.

</details>

---

## Documentation

The detailed guides are in Chinese for now.

| Topic | What it covers | Link |
| :--- | :--- | :--- |
| **User guide** | Rooms, joining from a browser, noise reduction, screen sharing, shortcuts, tray icon, exporting logs, ports | [docs/GUIDE.md](../GUIDE.md) |
| **Self-hosting** | Server requirements, Windows and Linux setup, traffic estimates, who can see what | [docs/SERVER.md](../SERVER.md) |
| **Development** | Building every version, code layout, translating the interface, packaging | [docs/DEVELOPMENT.md](../DEVELOPMENT.md) |

---

## Contributing

Bug reports and ideas are welcome in [Issues](../../../../issues), and so are pull requests.

- **Reporting a problem**: Include the app version, how to reproduce it, and the error log: at the bottom of Settings, find “Error log” and click “Export”. The log has no nicknames, room names, passwords or chat, and only the first half of IP addresses.
- **Changing the code**: Interface text is written in Chinese in the code, with English in `src/lib/en.ts`. A missing translation fails the build.
- **Drawing an avatar**: Follow the format in `src/ui/faces.ts`. Fourteen lines of text make a new one.

---

## License and Notes

Released under the [MIT License](../../LICENSE). Third-party code, fonts and icons are listed in [THIRD_PARTY_NOTICES.md](../../THIRD_PARTY_NOTICES.md), and every dependency with its license text in [THIRD_PARTY_LICENSES.txt](../../THIRD_PARTY_LICENSES.txt).

- **Who can see what**: Voice is encrypted between members, and a server only forwards it without being able to listen. Shared screens and chat are encrypted on the way but pass through the server, so whoever runs it could technically see them. Only use a server run by you or a friend you trust.
- **No VPN included**: PixelTalkie does not provide a VPN or proxy. If you are not on the same local network, bring your own VPN app or server.
- **Old name**: Versions up to 0.9.5 were called Contact. Your settings carry over, and old and new versions can share a room.
