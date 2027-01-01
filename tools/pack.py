"""把编译好的程序放进 release/版本号/，就是发布页上的那几个文件。先按开发文档编译，再运行：python tools/pack.py
Windows 上只给一个 exe。Linux 要靠脚本安装，所以是一个压缩包，里面只有程序和安装用的两个文件。
只要其中几个就写上名字里的一部分，例如 python tools/pack.py linux"""
import hashlib, json, os, shutil, sys, tarfile

os.chdir(os.path.join(os.path.dirname(os.path.abspath(__file__)), ".."))
VERSION = json.load(open("package.json", encoding="utf8"))["version"]
OUT = f"release/{VERSION}/"
PAGE = ["src", "public", "index.html", "vite.config.ts", "package.json", "package-lock.json"]
CORE = ["core/src", "core/Cargo.toml"]
APP = [*PAGE, *CORE, "src-tauri/src", "src-tauri/build.rs", "src-tauri/Cargo.toml", "src-tauri/Cargo.lock", "src-tauri/tauri.conf.json"]
SERVER = [*PAGE, *CORE, "server/src", "server/build.rs", "server/Cargo.toml", "server/Cargo.lock"]
INSTALL = ["server/linux/install.sh", "server/linux/pixeltalkie-server.service"]
# 名字里不带版本号：README 的下载链接不用每次改，更新时直接覆盖，防火墙也不会再问一遍
FILES = [
    ("PixelTalkie.exe", "src-tauri/target/release/pixeltalkie.exe", APP),
    ("PixelTalkie-arm64.exe", "src-tauri/target-arm64/aarch64-pc-windows-gnullvm/release/pixeltalkie.exe", APP),
    ("PixelTalkie-Server.exe", "server/target/release/pixeltalkie-server.exe", SERVER),
    ("PixelTalkie-Server-linux.tar.gz", "server/target/x86_64-unknown-linux-musl/release/pixeltalkie-server", SERVER),
]
wanted = [f for f in FILES if len(sys.argv) < 2 or any(a.lower() in f[0].lower() for a in sys.argv[1:])]


def newest(paths):
    files = [p for p in paths if os.path.isfile(p)]
    files += [os.path.join(d, n) for p in paths if os.path.isdir(p) for d, _, names in os.walk(p) for n in names]
    return max(files, key=os.path.getmtime)


problems = [] if wanted else ["没有这个名字的文件，可以选：" + "  ".join(f[0] for f in FILES)]
# 网页先编译到 dist，再装进程序里。只重新编译程序的话，装进去的还是旧网页
if not os.path.exists("dist/index.html"):
    problems.append("网页还没有编译，先运行 npm run build")
elif os.path.getmtime("dist/index.html") < os.path.getmtime(newest(PAGE)):
    problems.append(f"网页编译之后又改过 {newest(PAGE)}，先运行 npm run build，再重新编译程序")
for name, program, sources in wanted:
    source = newest([*sources, *(["dist"] if os.path.isdir("dist") else [])])
    if not os.path.exists(program):
        problems.append(f"{name}：还没有编译")
    elif os.path.getmtime(program) < os.path.getmtime(source):
        problems.append(f"{name}：编译之后又改过 {source}")
    if os.path.exists(OUT + name):
        problems.append(f"{OUT}{name} 已经有了，要重新生成就先移走它")
problems += [f"{f}：换行是 Windows 的，在 Linux 上不能用" for f in INSTALL if b"\r" in open(f, "rb").read()]
if problems:
    sys.exit("没有生成：\n  " + "\n  ".join(problems))


def as_root(info):
    """不带上这台电脑的用户名，并且让程序和脚本可以运行"""
    info.uid = info.gid = 0
    info.uname = info.gname = "root"
    info.mode = 0o644 if info.name.endswith(".service") else 0o755
    return info


os.makedirs(OUT, exist_ok=True)
for name, program, _ in wanted:
    if name.endswith(".tar.gz"):
        with tarfile.open(OUT + name, "x:gz", compresslevel=9) as t:
            for f in [program, *INSTALL]:
                t.add(f, "PixelTalkie-Server/" + os.path.basename(f), filter=as_root)
    else:
        shutil.copyfile(program, OUT + name)
    data = open(OUT + name, "rb").read()
    print(hashlib.sha256(data).hexdigest(), f"{len(data) / 1e6:5.1f} MB", name)
