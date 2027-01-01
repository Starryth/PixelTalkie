#!/bin/sh
# 安装或更新 PixelTalkie 服务端，并设成开机自动运行：sudo sh install.sh
# 卸载（配置和密码会留下）：                     sudo sh install.sh remove
# Install or update the PixelTalkie server and start it with the system: sudo sh install.sh
# Remove it (settings and password stay):                                sudo sh install.sh remove
set -eu
cd "$(dirname "$0")"

APP=/usr/local/bin/pixeltalkie-server
UNIT=/etc/systemd/system/pixeltalkie-server.service
BUFFERS=/etc/sysctl.d/90-pixeltalkie-server.conf
DATA=/var/lib/pixeltalkie-server

# 和程序一样：没设语言、或者设的是中文，就用中文，否则用英文
L=${LC_ALL:-${LC_MESSAGES:-${LANG:-}}}
say() { case "$L" in ""|zh*|C|C.*|POSIX) echo "$1" ;; *) echo "$2" ;; esac; }

[ "$(id -u)" = 0 ] || { say "需要管理员权限，请运行：sudo sh install.sh" "Administrator rights are needed. Run: sudo sh install.sh"; exit 1; }
command -v systemctl >/dev/null || { say "这个系统没有 systemd。可以直接运行：./pixeltalkie-server 配置文件夹" "This system has no systemd. You can run it directly: ./pixeltalkie-server <config folder>"; exit 1; }

if [ "${1:-}" = remove ]; then
    systemctl disable --now pixeltalkie-server || true
    rm -f "$APP" "$UNIT" "$BUFFERS"
    systemctl daemon-reload
    say "已卸载。配置和密码还在 $DATA，不要的话自己删掉。" "Removed. The settings and password are still in $DATA. Delete that folder if you no longer need them."
    exit
fi

[ "$(uname -m)" = x86_64 ] || { say "这个程序只能在 64 位 x86 服务器上运行，这台是 $(uname -m)" "This program only runs on 64-bit x86 servers. This one is $(uname -m)"; exit 1; }

# 先放在旁边再换过去，更新时不会碰到“文件正在使用”
install -m 755 pixeltalkie-server "$APP.new"
mv -f "$APP.new" "$APP"
install -m 644 pixeltalkie-server.service "$UNIT"
# 共享画面来得很密，系统默认允许的网络缓冲太小
printf 'net.core.rmem_max = 4194304\nnet.core.wmem_max = 4194304\n' > "$BUFFERS"
sysctl -q -p "$BUFFERS" || say "没能放大网络缓冲，不影响使用，多人看共享时可能掉帧" "Could not enlarge the network buffers. It still works, but a share with many viewers may drop frames"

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
say "PixelTalkie 服务端正在运行，以后开机会自动启动。" "The PixelTalkie server is running and will start with the system."
echo
if ! [ "$PORT" -gt 0 ] 2>/dev/null; then
    say "房间名、密码和端口在 $DATA/pixeltalkie-server.json 里。" "The room name, password and port are in $DATA/pixeltalkie-server.json."
    say "要在安全组里放行：这个端口的 TCP 和 UDP，还有加 1 那个端口的 UDP。" "Allow these in the security group: TCP and UDP on that port, and UDP on the next one."
    exit
fi
VIDEO=$((PORT + 1))
say "  房间名  $(value name)" "  Room      $(value name)"
say "  密码    $(value password)" "  Password  $(value password)"
say "  端口    $PORT" "  Port      $PORT"
echo
say "朋友在软件大厅里选“服务器”，填这台服务器的公网 IP 和上面的密码。" "Friends open the Server tab in PixelTalkie and enter this server's public IP and the password above."
[ "$PORT" = 47800 ] || say "端口改过，地址要写成 公网IP:$PORT" "The port was changed, so the address is <public IP>:$PORT"
say "在云服务器控制台的安全组里放行：TCP $PORT，UDP $PORT 和 $VIDEO" "Allow these in the security group of your cloud provider: TCP $PORT, UDP $PORT and $VIDEO"
if command -v ufw >/dev/null && ufw status | grep -q "^Status: active"; then
    echo
    say "这台服务器还开着 ufw 防火墙，要再运行：" "The ufw firewall is also on. Run:"
    echo "  sudo ufw allow $PORT/tcp"
    echo "  sudo ufw allow $PORT:$VIDEO/udp"
fi
if command -v firewall-cmd >/dev/null && firewall-cmd --state >/dev/null 2>&1; then
    echo
    say "这台服务器还开着 firewalld 防火墙，要再运行：" "The firewalld firewall is also on. Run:"
    echo "  sudo firewall-cmd --permanent --add-port=$PORT/tcp --add-port=$PORT-$VIDEO/udp"
    echo "  sudo firewall-cmd --reload"
fi
