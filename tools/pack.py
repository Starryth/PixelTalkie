"""把编译好的程序打成 release/ 里的压缩包。先按 README 的“开发”一节编译，再运行：python tools/pack.py
只打其中几个就写上名字里的一部分，例如 python tools/pack.py linux"""
import json, os, sys, tarfile, zipfile

os.chdir(os.path.join(os.path.dirname(os.path.abspath(__file__)), ".."))
VERSION = json.load(open("package.json", encoding="utf8"))["version"]
X64 = "src-tauri/target/release/"
ARM = "src-tauri/target-arm64/aarch64-pc-windows-gnullvm/release/"
LINUX = "server/target/x86_64-unknown-linux-musl/release/"
LINUX_DOCS = "docs/PixelTalkie-Server-Linux/"
LEGAL = ["LICENSE", "THIRD_PARTY_NOTICES.md", "THIRD_PARTY_LICENSES.txt"]
APP = ["src", "public", "core/src", "src-tauri/src", "src-tauri/build.rs", "package.json", "src-tauri/Cargo.toml"]
SERVER = ["src", "public", "core/src", "server/src", "package.json", "server/Cargo.toml"]
# 压缩包，里面的文件夹，程序，其他文件，由哪些代码编译而来
PACKS = [
    (f"PixelTalkie-{VERSION}.zip", "PixelTalkie", X64 + "pixeltalkie.exe", ["docs/PixelTalkie/使用说明.txt"], APP),
    (f"PixelTalkie-{VERSION}-arm64.zip", "PixelTalkie", ARM + "pixeltalkie.exe", ["docs/PixelTalkie/使用说明.txt"], APP),
    (f"PixelTalkie-Server-{VERSION}.zip", "PixelTalkie-Server", "server/target/release/pixeltalkie-server.exe", ["docs/PixelTalkie-Server/使用说明.txt"], SERVER),
    (
        f"PixelTalkie-Server-{VERSION}-linux.tar.gz",
        "PixelTalkie-Server",
        LINUX + "pixeltalkie-server",
        [LINUX_DOCS + n for n in ("install.sh", "pixeltalkie-server.service", "使用说明.txt")],
        SERVER,
    ),
]
wanted = [p for p in PACKS if len(sys.argv) < 2 or any(a.lower() in p[0].lower() for a in sys.argv[1:])]


def newest(paths):
    files = [p for p in paths if os.path.isfile(p)]
    files += [os.path.join(d, n) for p in paths if os.path.isdir(p) for d, _, names in os.walk(p) for n in names]
    return max(files, key=os.path.getmtime)


problems = [] if wanted else ["没有这个名字的压缩包，可以选：" + "  ".join(p[0] for p in PACKS)]
for name, _, program, others, sources in wanted:
    source = newest(sources)
    if not os.path.exists(program):
        problems.append(f"{name}：还没有编译")
    elif os.path.getmtime(program) < os.path.getmtime(source):
        problems.append(f"{name}：编译之后又改过 {source}")
    if os.path.exists("release/" + name):
        problems.append(f"release/{name} 已经有了，要重新打包就先移走它")
    if name.endswith(".tar.gz"):
        problems += [f"{f}：换行是 Windows 的，在 Linux 上不能用" for f in others if b"\r" in open(f, "rb").read()]
if problems:
    sys.exit("没有打包：\n  " + "\n  ".join(problems))


def as_root(info):
    """不带上这台电脑的用户名，并且让程序和脚本可以运行"""
    info.uid = info.gid = 0
    info.uname = info.gname = "root"
    info.mode = 0o755 if info.name.endswith(("/pixeltalkie-server", ".sh")) else 0o644
    return info


os.makedirs("release", exist_ok=True)
for name, folder, program, others, _ in wanted:
    target = "release/" + name
    files = sorted([program, *others, *LEGAL], key=os.path.basename)
    if name.endswith(".zip"):
        with zipfile.ZipFile(target, "x", zipfile.ZIP_DEFLATED, compresslevel=9) as z:
            for f in files:
                z.write(f, f"{folder}/{os.path.basename(f)}")
        with zipfile.ZipFile(target) as z:
            assert z.testzip() is None, target
            inside = z.namelist()
    else:
        with tarfile.open(target, "x:gz", compresslevel=9) as t:
            for f in files:
                t.add(f, f"{folder}/{os.path.basename(f)}", filter=as_root)
        with tarfile.open(target) as t:
            inside = t.getnames()
    print(target, round(os.path.getsize(target) / 1e6, 1), "MB", [os.path.basename(n) for n in inside])
