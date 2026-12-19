#!/usr/bin/env bash
# 在 WSL/Linux 里打包：dist-linux/fuck-compressor_<ver>_amd64.deb 和便携 tar.gz。
# 用法： wsl.exe -d Ubuntu-24.04 -- bash /mnt/d/claude/fuck/scripts/build-linux-deb.sh
set -euo pipefail
VER="0.4.0"
ROOT="${ROOT:-/mnt/d/claude/fuck}"
DIST="$ROOT/dist-linux"
WORK="${WORK:-$HOME/fuck-pkg}"
STAGE="$WORK/root"

for f in fuck fuck-gui fuck-static; do
  [ -x "$DIST/$f" ] || { echo "missing $DIST/$f (run scripts/build-linux-wsl.sh first)"; exit 1; }
done

rm -rf "$STAGE" && mkdir -p "$STAGE"/DEBIAN
install -Dm755 "$DIST/fuck"        "$STAGE/usr/bin/fuck"
install -Dm755 "$DIST/fuck-gui"    "$STAGE/usr/bin/fuck-gui"
install -Dm755 "$DIST/fuck-static" "$STAGE/usr/bin/fuck-static"
install -Dm644 "$ROOT/installer/linux/fuck-gui.desktop" "$STAGE/usr/share/applications/fuck-gui.desktop"
install -Dm644 "$ROOT/installer/linux/fuck-compressor.xml" "$STAGE/usr/share/mime/packages/fuck-compressor.xml"
for s in 16 24 32 48 64 128 256 512; do
  case $s in 16) d=16x16;; 24) d=24x24;; 32) d=32x32;; 48) d=48x48;; 64) d=64x64;; 128) d=128x128;; 256) d=256x256;; 512) d=512x512;; esac
  install -Dm644 "$ROOT/assets/icon/fuck_$s.png" "$STAGE/usr/share/icons/hicolor/$d/apps/fuck.png"
done
install -Dm644 "$ROOT/assets/icon/fuck_256.png" "$STAGE/usr/share/pixmaps/fuck.png"
install -Dm644 "$ROOT/README.md" "$STAGE/usr/share/doc/fuck-compressor/README.md"
install -Dm644 "$ROOT/docs/linux.md" "$STAGE/usr/share/doc/fuck-compressor/linux.md"
# 压缩文档
gzip -9n "$STAGE/usr/share/doc/fuck-compressor/README.md"

cat > "$STAGE/DEBIAN/postinst" <<'POST'
#!/bin/sh
set -e
if command -v update-desktop-database >/dev/null 2>&1; then update-desktop-database -q /usr/share/applications || true; fi
if command -v gtk-update-icon-cache >/dev/null 2>&1; then gtk-update-icon-cache -q -t /usr/share/icons/hicolor || true; fi
if command -v update-mime-database >/dev/null 2>&1; then update-mime-database /usr/share/mime || true; fi
exit 0
POST
cat > "$STAGE/DEBIAN/postrm" <<'POST'
#!/bin/sh
set -e
if command -v update-desktop-database >/dev/null 2>&1; then update-desktop-database -q /usr/share/applications || true; fi
if command -v gtk-update-icon-cache >/dev/null 2>&1; then gtk-update-icon-cache -q -t /usr/share/icons/hicolor || true; fi
if command -v update-mime-database >/dev/null 2>&1; then update-mime-database /usr/share/mime || true; fi
exit 0
POST
chmod 755 "$STAGE/DEBIAN/postinst" "$STAGE/DEBIAN/postrm"

SIZE_KB=$(du -sk "$STAGE" | cut -f1)
cat > "$STAGE/DEBIAN/control" <<CTRL
Package: fuck-compressor
Version: $VER
Architecture: amd64
Maintainer: seagull <seagull@local>
Installed-Size: $SIZE_KB
Depends: libc6 (>= 2.34), libgcc-s1
Recommends: xdg-utils, xdg-desktop-portal, libgl1, libegl1, libxkbcommon0, libxkbcommon-x11-0, libxcursor1, libxi6, libxrandr2, fonts-wqy-microhei | fonts-noto-cjk
Section: utils
Priority: optional
Description: Fuck压缩 - self-developed compression tool (.fuck / zip / tar / tar.gz)
 Fuck压缩 desktop GUI (fuck-gui) + CLI (fuck) + static musl CLI (fuck-static).
 Self-developed LZC / FCM / FCM-Lite compression engine with its own .fuck container
 (XChaCha20-Poly1305 + Argon2id encryption) and zip / tar / tar.gz compatibility.
CTRL
chmod 644 "$STAGE/DEBIAN/control"

DEB="$DIST/fuck-compressor_${VER}_amd64.deb"
dpkg-deb --root-owner-group -Zxz --build "$STAGE" "$DEB" >/dev/null
echo "deb: $DEB ($(du -h "$DEB" | cut -f1))"

# 便携 tar.gz（含 install.sh，支持 --user 装到 ~/.local）
TARW="$WORK/tarroot"; rm -rf "$TARW"; mkdir -p "$TARW/Fuck压缩-$VER-linux-x86_64"/{bin,share/applications,share/mime/packages,share/icons/hicolor/256x256/apps,share/pixmaps}
T="$TARW/Fuck压缩-$VER-linux-x86_64"
cp "$DIST/fuck" "$DIST/fuck-gui" "$DIST/fuck-static" "$T/bin/"
cp "$ROOT/installer/linux/fuck-gui.desktop" "$T/share/applications/"
cp "$ROOT/installer/linux/fuck-compressor.xml" "$T/share/mime/packages/"
cp "$ROOT/assets/icon/fuck_256.png" "$T/share/icons/hicolor/256x256/apps/fuck.png"
cp "$ROOT/assets/icon/fuck_256.png" "$T/share/pixmaps/fuck.png"
cp "$ROOT/docs/linux.md" "$T/README-Linux.md"
cat > "$T/install.sh" <<'INS'
#!/bin/sh
# Fuck压缩 便携安装脚本： sudo ./install.sh          -> /usr/local
#                        ./install.sh --user          -> ~/.local
set -e
HERE=$(cd "$(dirname "$0")" && pwd)
if [ "${1:-}" = "--user" ]; then PREFIX="$HOME/.local"; else PREFIX=/usr/local; fi
install -d "$PREFIX/bin" "$PREFIX/share/applications" "$PREFIX/share/icons/hicolor/256x256/apps" "$PREFIX/share/pixmaps"
install -m755 "$HERE/bin/fuck" "$HERE/bin/fuck-gui" "$HERE/bin/fuck-static" "$PREFIX/bin/"
install -m644 "$HERE/share/icons/hicolor/256x256/apps/fuck.png" "$PREFIX/share/icons/hicolor/256x256/apps/fuck.png"
install -m644 "$HERE/share/pixmaps/fuck.png" "$PREFIX/share/pixmaps/fuck.png"
sed "s#/usr/bin/fuck-gui#$PREFIX/bin/fuck-gui#g" "$HERE/share/applications/fuck-gui.desktop" > "$PREFIX/share/applications/fuck-gui.desktop"
chmod 644 "$PREFIX/share/applications/fuck-gui.desktop"
echo "installed to $PREFIX/bin: fuck, fuck-gui, fuck-static"
echo "desktop entry: $PREFIX/share/applications/fuck-gui.desktop (icon: fuck)"
INS
chmod 755 "$T/install.sh"
TARBALL="$DIST/fuck-compressor-${VER}-linux-x86_64.tar.gz"
tar -C "$TARW" -czf "$TARBALL" "Fuck压缩-$VER-linux-x86_64"
echo "tar: $TARBALL ($(du -h "$TARBALL" | cut -f1))"
(cd "$DIST" && sha256sum fuck fuck-gui fuck-static "fuck-compressor_${VER}_amd64.deb" "fuck-compressor-${VER}-linux-x86_64.tar.gz" > SHA256SUMS.txt)
