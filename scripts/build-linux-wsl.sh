#!/usr/bin/env bash
# 在 WSL Ubuntu 24.04 里构建 Fuck压缩 Linux 端（fuck / fuck-gui / 静态 CLI），产物写到 /mnt/d/claude/fuck/dist-linux。
# 用法： wsl.exe -d Ubuntu-24.04 -- bash /mnt/d/claude/fuck/scripts/build-linux-wsl.sh
set -euo pipefail

SRC_WIN="${SRC_WIN:-/mnt/d/claude/fuck}"
DIST_WIN="${DIST_WIN:-/mnt/d/claude/fuck/dist-linux}"
WORK="${WORK:-$HOME/fuck}"          # 必须在 Linux 文件系统里编（/mnt/d 是 9p，很慢）
export PATH="$HOME/.cargo/bin:$PATH"

echo "== 1/6 system packages =="
if ! command -v gcc >/dev/null || [ ! -x /usr/bin/xvfb-run ] || ! command -v musl-gcc >/dev/null; then
  export DEBIAN_FRONTEND=noninteractive
  apt-get update -qq
  apt-get install -y -qq build-essential pkg-config curl ca-certificates \
    xvfb libgl1-mesa-dri libegl1 libxkbcommon0 libxkbcommon-x11-0 \
    libxcursor1 libxi6 libxrandr2 fonts-wqy-microhei xz-utils musl-tools
fi

echo "== 2/6 rust toolchain (rsproxy) =="
if ! command -v rustc >/dev/null; then
  export RUSTUP_DIST_SERVER=https://rsproxy.cn RUSTUP_UPDATE_ROOT=https://rsproxy.cn/rustup
  curl -sSf https://rsproxy.cn/rustup-init.sh -o /tmp/rustup-init.sh
  sh /tmp/rustup-init.sh -y --default-toolchain stable --profile minimal
fi
mkdir -p "$HOME/.cargo"
if [ ! -f "$HOME/.cargo/config.toml" ]; then
  cat > "$HOME/.cargo/config.toml" <<'CFG'
[source.crates-io]
replace-with = "rsproxy-sparse"

[source.rsproxy-sparse]
registry = "sparse+https://rsproxy.cn/index/"

[net]
git-fetch-with-cli = true
CFG
fi
rustc --version

echo "== 3/6 sync sources -> $WORK =="
mkdir -p "$WORK"
cd "$SRC_WIN"
tar --exclude=./target --exclude=./.git --exclude='*.fuck' --exclude=./_tmp --exclude=./_qa --exclude=./dist-linux --exclude=./dist-win -cf - . | tar -C "$WORK" -xf -

echo "== 4/6 build glibc (fuck + fuck-gui) =="
cd "$WORK"
cargo build --release

echo "== 5/6 build static CLI (musl) =="
rustup target add x86_64-unknown-linux-musl >/dev/null
cargo build --release --target x86_64-unknown-linux-musl -p fuck-cli

echo "== 6/6 collect -> $DIST_WIN =="
mkdir -p "$DIST_WIN"
cp "$WORK/target/release/fuck" "$DIST_WIN/fuck"
cp "$WORK/target/release/fuck-gui" "$DIST_WIN/fuck-gui"
cp "$WORK/target/x86_64-unknown-linux-musl/release/fuck" "$DIST_WIN/fuck-static"
# 保留已打好的 deb/tar.gz 哈希（build-linux-deb.sh 生成的），只重算存在的前 3/5 项
cd "$DIST_WIN" && {
  sha256sum fuck fuck-gui fuck-static
  for f in fuck-compressor_*_amd64.deb fuck-compressor-*-linux-x86_64.tar.gz; do
    if [ -f "$f" ]; then sha256sum "$f"; fi
  done
} > SHA256SUMS.txt && cat SHA256SUMS.txt
echo "done: $DIST_WIN"
