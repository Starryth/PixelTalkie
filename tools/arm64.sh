#!/bin/bash
# 编译 Windows ARM64 版。用法：先 npm run build，再 bash tools/arm64.sh [cargo 的子命令和参数]
# 编译器来自 https://github.com/mstorsjo/llvm-mingw ，解压在这个文件夹里
cd "$(dirname "$0")/.."
T=$(ls -d "$PWD"/tools/llvm-mingw-*-x86_64/bin | tail -1)
# 图标资源那一步只认 PATH 里叫 windres 的程序，本机的那个不支持 ARM64，所以单独把它换掉；
# 其余的仍然让本机的工具排在前面，因为有一部分程序是编译时在本机运行的
mkdir -p tools/arm64-bin && cp -u "$T/windres.exe" tools/arm64-bin/
export MINGW_CHOST=aarch64-w64-mingw32
export PATH="$PWD/tools/arm64-bin:$HOME/.cargo/bin:/c/msys64/ucrt64/bin:$T:$PATH"
export CARGO_TARGET_AARCH64_PC_WINDOWS_GNULLVM_LINKER=aarch64-w64-mingw32-clang
export CC_aarch64_pc_windows_gnullvm=aarch64-w64-mingw32-clang AR_aarch64_pc_windows_gnullvm=aarch64-w64-mingw32-ar
# 输出单独放，不和本机版混用
exec cargo "${1:-build}" --release --features tauri/custom-protocol --target aarch64-pc-windows-gnullvm --target-dir src-tauri/target-arm64 --manifest-path src-tauri/Cargo.toml "${@:2}"
