#!/usr/bin/env bash
# 构建 Fuck压缩 iOS ipa（Windows / 无 Mac / 无 Xcode）：
#   1) cargo 交叉编译 crates/fuck-ios -> libfuck_core_ios.a (aarch64-apple-ios staticlib)
#   2) 把静态库成员里的 LC_VERSION_MIN_IPHONEOS 改写成 MACOSX（Zig 的 macOS 链接器只收 macOS 目标文件）
#   3) ios-ipa 工具链：zig cc 编 ObjC -> 扫 SDK tbd 生成 stub dylib -> 链接 -> 改回 iOS 平台 -> 打 ipa
# 用法（Git Bash）： bash scripts/build-ios.sh
set -euo pipefail
FUCK_ROOT="$(cd "$(dirname "$0")/.." && pwd)"
APP="${APP:-/d/claude/fuck-ios}"
IPA_TOOLS="${IPA_TOOLS:-/d/claude/ios-ipa/tools}"
APP_W="$(cd "$APP" && pwd -W)"
# All paths can be overridden from the environment (RUSTUP_HOME / CARGO_HOME / IPA_TOOLS / APP).
export RUSTUP_HOME="${RUSTUP_HOME:-D:/rustup}"
export CARGO_HOME="${CARGO_HOME:-D:/cargo}"
RUSTUP_BIN="${RUSTUP_BIN:-$CARGO_HOME/bin/rustup}"
CARGO_BIN="${CARGO_BIN:-$CARGO_HOME/bin/cargo}"
export MSYS2_ARG_CONV_EXCL='*'
command -v "$CARGO_BIN" >/dev/null 2>&1 || CARGO_BIN="$(command -v cargo || true)"
command -v "$RUSTUP_BIN" >/dev/null 2>&1 || RUSTUP_BIN="$(command -v rustup || true)"
[ -n "$CARGO_BIN" ] || { echo "cargo not found (set CARGO_HOME or CARGO_BIN)" >&2; exit 1; }

cd "$FUCK_ROOT"
echo "== rust target =="
if [ ! -d "$RUSTUP_HOME/toolchains/stable-x86_64-pc-windows-gnu/lib/rustlib/aarch64-apple-ios" ] \
   && ! "$RUSTUP_BIN" target list --installed --toolchain stable-x86_64-pc-windows-gnu | grep -q aarch64-apple-ios; then
  RUSTUP_DIST_SERVER=https://rsproxy.cn RUSTUP_UPDATE_ROOT=https://rsproxy.cn/rustup "$RUSTUP_BIN" target add aarch64-apple-ios --toolchain stable-x86_64-pc-windows-gnu
fi
echo "== cargo build fuck-ios (aarch64-apple-ios) =="
"$CARGO_BIN" +stable-x86_64-pc-windows-gnu build --release -p fuck-ios --target aarch64-apple-ios

echo "== patch staticlib platform -> macOS for linking =="
mkdir -p "$APP/link"
python "$APP_W/tools/patch_ar.py" "$(cd "$FUCK_ROOT" && pwd -W)/target/aarch64-apple-ios/release/libfuck_core_ios.a" 1 "$APP_W/link/libfuck_core_ios_mac.a"

[ -f "$APP/icon.png" ] || cp "$FUCK_ROOT/assets/icon/fuck_1024.png" "$APP/icon.png"

echo "== objc + link + package =="
cd "$APP"
EXTRA_STATIC_LIBS="link/libfuck_core_ios_mac.a" VERSION="${VERSION:-0.4.0}" BUILDNO="${BUILDNO:-4}" APP_DISPLAY="Fuck压缩" \
  bash "$IPA_TOOLS/build_ipa.sh" "$APP_W" FuckCompressor com.fuck.compressor 15.0
mkdir -p "$APP/dist"
cp "$APP/dist/FuckCompressor.ipa" "$APP/dist/FuckCompressor-0.4.0-arm64.ipa"
ls -la "$APP/dist/"
