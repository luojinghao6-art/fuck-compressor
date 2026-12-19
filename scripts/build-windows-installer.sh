#!/usr/bin/env bash
# 编译 Windows 安装包（需先编好 target/release/fuck-gui.exe 与 fuck.exe，并装好 Inno Setup 7）。
# 用法（Git Bash）： bash scripts/build-windows-installer.sh
set -euo pipefail
cd "$(dirname "$0")/.."
ISCC="${ISCC:-/d/claude/tools/innosetup7/ISCC.exe}"
for f in target/release/fuck-gui.exe target/release/fuck.exe assets/icon/fuck.ico; do
  [ -f "$f" ] || { echo "missing $f"; exit 1; }
done
mkdir -p dist-win
echo "== cargo build --release (windows-gnu) =="
RUSTUP_HOME=${RUSTUP_HOME:-D:/rustup} CARGO_HOME=${CARGO_HOME:-D:/cargo} \
  cargo +stable-x86_64-pc-windows-gnu build --release
echo "== ISCC =="
"$ISCC" installer/windows/fuck.iss
ls -la dist-win
