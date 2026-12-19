#!/usr/bin/env bash
# 构建 Fuck压缩 Android APK：
#   1) cargo 交叉编译 crates/fuck-android -> libfuck_core.so（arm64-v8a + x86_64，NDK r27c clang 包装脚本）
#   2) 拷进 D:\claude\fuck-android\app\src\main\jniLibs\<abi>\
#   3) Gradle assembleRelease（AGP 9.4.1 + Gradle 9.8.1，JDK 17）-> dist/Fuck压缩-Android-v0.4.0.apk
# 用法（Git Bash）： bash scripts/build-android.sh
set -euo pipefail
FUCK_ROOT="$(cd "$(dirname "$0")/.." && pwd)"
APP="${APP:-/d/claude/fuck-android}"
NDK="${NDK:-D:/android-sdk/ndk/android-ndk-r27c/toolchains/llvm/prebuilt/windows-x86_64/bin}"
export RUSTUP_HOME="${RUSTUP_HOME:-D:/rustup}"
export CARGO_HOME="${CARGO_HOME:-D:/cargo}"
export CARGO_TARGET_AARCH64_LINUX_ANDROID_LINKER="$NDK/aarch64-linux-android26-clang.cmd"
export CARGO_TARGET_X86_64_LINUX_ANDROID_LINKER="$NDK/x86_64-linux-android26-clang.cmd"
export CC_aarch64_linux_android="$NDK/aarch64-linux-android26-clang.cmd"
export CC_x86_64_linux_android="$NDK/x86_64-linux-android26-clang.cmd"
export AR_aarch64_linux_android="$NDK/llvm-ar.exe"
export AR_x86_64_linux_android="$NDK/llvm-ar.exe"
# 16 KB page-size devices (Android 15+, e.g. Pixel 8/9, Android 16 phones): NDK r27c does not
# enable this by default, without it dlopen() of the .so fails on 16 KB-page kernels.
export CARGO_TARGET_AARCH64_LINUX_ANDROID_RUSTFLAGS="-C link-arg=-Wl,-z,max-page-size=16384"
export CARGO_TARGET_X86_64_LINUX_ANDROID_RUSTFLAGS="-C link-arg=-Wl,-z,max-page-size=16384"

cd "$FUCK_ROOT"
echo "== rust targets =="
INSTALLED=$(/d/cargo/bin/rustup target list --installed --toolchain stable-x86_64-pc-windows-gnu)
if ! echo "$INSTALLED" | grep -q aarch64-linux-android || ! echo "$INSTALLED" | grep -q x86_64-linux-android; then
  RUSTUP_DIST_SERVER=https://rsproxy.cn RUSTUP_UPDATE_ROOT=https://rsproxy.cn/rustup /d/cargo/bin/rustup target add aarch64-linux-android x86_64-linux-android --toolchain stable-x86_64-pc-windows-gnu
fi
echo "== cargo build fuck-android (arm64-v8a) =="
cargo +stable-x86_64-pc-windows-gnu build --release -p fuck-android --target aarch64-linux-android
echo "== cargo build fuck-android (x86_64) =="
cargo +stable-x86_64-pc-windows-gnu build --release -p fuck-android --target x86_64-linux-android
mkdir -p "$APP/app/src/main/jniLibs/arm64-v8a" "$APP/app/src/main/jniLibs/x86_64"
cp target/aarch64-linux-android/release/libfuck_core.so "$APP/app/src/main/jniLibs/arm64-v8a/"
cp target/x86_64-linux-android/release/libfuck_core.so "$APP/app/src/main/jniLibs/x86_64/"

echo "== gradle assembleRelease =="
cd "$APP"
export JAVA_HOME="${JAVA_HOME_ANDROID:-C:\\jdk17_full\\jdk-17.0.12+7}"
./gradlew assembleRelease --console=plain -Dorg.gradle.internal.http.connectionTimeout=30000 -Dorg.gradle.internal.http.socketTimeout=60000
mkdir -p dist
cp app/build/outputs/apk/release/app-release.apk "dist/Fuck压缩-Android-v0.4.0.apk"
ls -la "dist/Fuck压缩-Android-v0.4.0.apk"
