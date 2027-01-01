# 自建服务器

[返回首页](../README.md) · [使用指南](GUIDE.md) · [开发](DEVELOPMENT.md)

服务器是一个一直开着的房间：大家都连到它，不用装组网软件，共享画面时也只需要上传一份。

## 需要什么样的服务器

| 项目 | 要求 |
| :--- | :--- |
| 系统 | 64 位 Windows，或带 systemd 的 64 位 x86 Linux |
| 网络 | 公网 IPv4。只有 IPv6 的服务器目前连不上 |
| 上传带宽 | 只说话 3 到 5 Mbps 就够；看共享时每位观众约 11 Mbps，见下面的“流量” |
| CPU、内存 | 要求很低。画面只转发、不重新编码，不需要显卡 |

要放行三个入站端口。云服务器在控制台的“安全组”里设置；家里的电脑要在路由器上做端口转发，而且宽带要有公网 IP：

| 协议 | 端口 | 用途 | 没放行时的现象 |
| :--- | :--- | :--- | :--- |
| TCP | 47800 | 进房间、聊天、网页版 | 连不上服务器 |
| UDP | 47800 | 语音 | 能进房间，但听不到声音 |
| UDP | 47801 | 共享画面 | 能说话，但看不到共享 |

## 在 Windows 上运行

1. [下载](../README.md#下载) `PixelTalkie-Server.exe`，放进一个单独的文件夹再运行，因为配置会生成在它旁边。窗口开着，服务器就开着。
2. 第一次运行会在旁边生成 `pixeltalkie-server.json`，里面是房间名、随机密码和端口。窗口里也会显示。想改就改这个文件，再重新运行。其中的 `id` 不要改。
   `language` 是服务端窗口里的文字：`zh` 中文，`en` 英文。朋友看到的界面由各自的软件决定，和它无关。
3. 放行上面的三个端口。Windows 防火墙询问时点允许；Windows Server 可能不询问，要自己在防火墙里添加。
4. 朋友在大厅选“服务器”，填地址和密码。连过一次就会记住，以后点“进入”。服务端和自己的软件在同一台电脑时，地址填 `127.0.0.1`。

不装软件的话，用浏览器打开 `https://服务器地址:47800`，证书警告照样点“高级”再继续访问。

旁边的 `web-cert.der` 和 `web-key.der` 是自动生成的加密证书。不要发给别人，也不要删，否则浏览器会重新警告。更新时用新的 exe 覆盖旧的，其他文件不动，密码就不变；从 0.9.5 及以前更新的话，把旧的 `contact-server.exe` 删掉，配置会自动沿用。

## 在 Linux 上运行

需要 64 位 x86 的服务器，系统带 systemd（Debian、Ubuntu 等）。不用另装别的东西。

```bash
curl -LO https://github.com/Starryth/PixelTalkie/releases/latest/download/PixelTalkie-Server-linux.tar.gz
tar xzf PixelTalkie-Server-linux.tar.gz
cd PixelTalkie-Server
sudo sh install.sh
```

装好后会显示随机密码和要放行的端口，以后开机自动运行。服务器连不上 GitHub 的话，先在自己的电脑上下载，再在 PowerShell 里传过去：`scp PixelTalkie-Server-linux.tar.gz 用户名@服务器IP:`。

| 要做什么 | 命令 |
| :--- | :--- |
| 看密码 | `sudo cat /var/lib/pixeltalkie-server/pixeltalkie-server.json` |
| 改房间名、密码或端口 | `sudo nano /var/lib/pixeltalkie-server/pixeltalkie-server.json`，再运行 `sudo systemctl restart pixeltalkie-server` |
| 看有没有在运行 | `systemctl status pixeltalkie-server` |
| 看日志 | `sudo tail /var/lib/pixeltalkie-server/pixeltalkie-server.log` |
| 停止、启动 | `sudo systemctl stop pixeltalkie-server`、`sudo systemctl start pixeltalkie-server` |
| 更新 | 下载新的压缩包，照上面再装一次，密码会保留 |
| 卸载 | `sudo sh install.sh remove`，配置和密码会留下 |

密码至少 6 个字，`id` 那一行不要改，端口不能小于 1024。改了端口要放行新的号码，共享画面用的端口是它加 1。
不想装成系统服务的话，直接运行 `./pixeltalkie-server 配置文件夹`，按 Ctrl+C 停止。

## 流量

按默认的 1080p 60 帧、推荐码率 10 Mbps 估算，4 个人时：

| | 共享者上传 | 服务器上传 |
| --- | --- | --- |
| 只说话 | 不到 1 Mbps | 约 1 到 2 Mbps |
| 一人共享，三人看 | 约 11 Mbps | 约 33 Mbps |

人多时按这样估算：

- 说话：16 个人的房间里，每个正在说话的人上传约 1 Mbps，服务器也为他转发约 1 Mbps。静音的人几乎不占流量。
- 共享：每多一个观众，多一份约 11 Mbps。15 个人看就是约 165 Mbps，直连时由共享者上传，用服务器时由服务器上传。

码率调得越高，两边的流量都越大。按流量计费的云服务器要留意这一项。带宽只有 3 到 5 Mbps 的服务器只够说话，看共享会卡。要共享的话，码率乘以观看的人数不能超过服务器的上传带宽。

## 谁能看到什么

- 语音在成员之间加密，服务器只转发，听不到内容。
- 共享画面和聊天在路上是加密的，但服务器要处理它们，所以管理服务器的人在技术上能看到。聊天记录只在内存里，重启就没了。
- 密码不会发给服务器。软件和服务器会互相确认对方知道密码，中间有人冒充时会连接失败。浏览器做不到这一点，只能靠证书警告。
- 服务器谁都能连到，密码请保留随机生成的那种，至少 6 个字。
- 同一个地址一分钟内输错 5 次密码，就要等一分钟。每个地址最多同时开 64 条连接，总共 256 条；连上来却一直不说话的会被断开。
