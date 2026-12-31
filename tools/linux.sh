#!/bin/bash
# 在 Windows 上编译 Linux 64 位的服务端。用法：先 npm run build，再 bash tools/linux.sh [cargo 的子命令和参数]
# 需要先运行 rustup target add x86_64-unknown-linux-musl，再把两样东西解压在这个文件夹里：
#   llvm-mingw，和 ARM64 版用的是同一个，用它的 clang 编译 C 代码
#   Zig（https://ziglang.org/download/ 的 x86_64-windows），只用它带的 Linux 头文件
# 结果不依赖系统里的任何库，所以各种发行版都能运行
cd "$(dirname "$0")/.."
T=$(ls -d "$PWD"/tools/llvm-mingw-*-x86_64/bin | tail -1)
H=$(ls -d tools/zig-x86_64-windows-*/lib/libc/include | tail -1)
H=$(cygpath -m "$PWD/$H")
export PATH="$HOME/.cargo/bin:/c/msys64/ucrt64/bin:$T:$PATH"
export CC_x86_64_unknown_linux_musl=clang AR_x86_64_unknown_linux_musl=llvm-ar
export CFLAGS_x86_64_unknown_linux_musl="-nostdlibinc"
for d in x86_64-linux-musl generic-musl x86-linux-any any-linux-any; do
    CFLAGS_x86_64_unknown_linux_musl+=" -isystem $H/$d"
done
export CARGO_TARGET_X86_64_UNKNOWN_LINUX_MUSL_LINKER=rust-lld
exec cargo "${1:-build}" --release --target x86_64-unknown-linux-musl --manifest-path server/Cargo.toml "${@:2}"
