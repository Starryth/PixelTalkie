#!/bin/sh
# 安装或更新 PixelTalkie 服务端，并设成开机自动运行：sudo sh install.sh
# 卸载（配置和密码会留下）：                     sudo sh install.sh remove
set -eu
cd "$(dirname "$0")"

APP=/usr/local/bin/pixeltalkie-server
UNIT=/etc/systemd/system/pixeltalkie-server.service
BUFFERS=/etc/sysctl.d/90-pixeltalkie-server.conf
DATA=/var/lib/pixeltalkie-server

[ "$(id -u)" = 0 ] || { echo "需要管理员权限，请运行：sudo sh install.sh"; exit 1; }
command -v systemctl >/dev/null || { echo "这个系统没有 systemd。可以直接运行：./pixeltalkie-server 配置文件夹"; exit 1; }

if [ "${1:-}" = remove ]; then
    systemctl disable --now pixeltalkie-server || true
    rm -f "$APP" "$UNIT" "$BUFFERS"
    systemctl daemon-reload
    echo "已卸载。配置和密码还在 $DATA，不要的话自己删掉。"
    exit
fi

[ "$(uname -m)" = x86_64 ] || { echo "这个程序只能在 64 位 x86 服务器上运行，这台是 $(uname -m)"; exit 1; }

# 先放在旁边再换过去，更新时不会碰到“文件正在使用”
install -m 755 pixeltalkie-server "$APP.new"
mv -f "$APP.new" "$APP"
install -m 644 pixeltalkie-server.service "$UNIT"
# 共享画面来得很密，系统默认允许的网络缓冲太小
printf 'net.core.rmem_max = 4194304\nnet.core.wmem_max = 4194304\n' > "$BUFFERS"
sysctl -q -p "$BUFFERS" || echo "没能放大网络缓冲，不影响使用，多人看共享时可能掉帧"

systemctl daemon-reload
systemctl enable -q pixeltalkie-server
systemctl restart pixeltalkie-server
sleep 2
if ! systemctl is-active -q pixeltalkie-server; then
    WHY=$(journalctl -u pixeltalkie-server -n 8 --no-pager -o cat | grep -E "启动失败|Could not start" | tail -n 1)
    [ -n "$WHY" ] && echo "$WHY" || journalctl -u pixeltalkie-server -n 8 --no-pager
    exit 1
fi

value() { tr -d '\r' < "$DATA/pixeltalkie-server.json" | sed -n "s/^ *\"$1\": *\"\{0,1\}\(.*[^\",]\)\"\{0,1\},\{0,1\} *\$/\1/p"; }
PORT=$(value port)
echo
echo "PixelTalkie 服务端正在运行，以后开机会自动启动。"
echo
if ! [ "$PORT" -gt 0 ] 2>/dev/null; then
    echo "房间名、密码和端口在 $DATA/pixeltalkie-server.json 里。"
    echo "要在安全组里放行：这个端口的 TCP 和 UDP，还有加 1 那个端口的 UDP。"
    exit
fi
VIDEO=$((PORT + 1))
echo "  房间名  $(value name)"
echo "  密码    $(value password)"
echo "  端口    $PORT"
echo
echo "朋友在软件大厅里选“服务器”，填这台服务器的公网 IP 和上面的密码。"
[ "$PORT" = 47800 ] || echo "端口改过，地址要写成 公网IP:$PORT"
echo "在云服务器控制台的安全组里放行：TCP $PORT，UDP $PORT 和 $VIDEO"
if command -v ufw >/dev/null && ufw status | grep -q "^Status: active"; then
    echo
    echo "这台服务器还开着 ufw 防火墙，要再运行："
    echo "  sudo ufw allow $PORT/tcp"
    echo "  sudo ufw allow $PORT:$VIDEO/udp"
fi
if command -v firewall-cmd >/dev/null && firewall-cmd --state >/dev/null 2>&1; then
    echo
    echo "这台服务器还开着 firewalld 防火墙，要再运行："
    echo "  sudo firewall-cmd --permanent --add-port=$PORT/tcp --add-port=$PORT-$VIDEO/udp"
    echo "  sudo firewall-cmd --reload"
fi
