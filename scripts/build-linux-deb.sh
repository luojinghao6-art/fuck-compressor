#!/usr/bin/env bash
# 在 WSL/Linux 里打包：dist-linux/fuck-compressor_<ver>_amd64.deb 和便携 tar.gz。
# 用法： wsl.exe -d Ubuntu-24.04 -- bash /mnt/d/claude/fuck/scripts/build-linux-deb.sh
# 输出尽量可复现：SOURCE_DATE_EPOCH（默认取 git 最后提交时间）+ tar --sort/--mtime/--owner=0 + gzip -n。
set -euo pipefail
umask 022
VER="0.4.0"
ROOT="${ROOT:-/mnt/d/claude/fuck}"
DIST="${DIST:-$ROOT/dist-linux}"
WORK="${WORK:-$HOME/fuck-pkg}"
STAGE="$WORK/root"
MAINT='seagull <seagull@users.noreply.github.com>'
export SOURCE_DATE_EPOCH="${SOURCE_DATE_EPOCH:-$(git -C "$ROOT" log -1 --format=%ct 2>/dev/null || echo 1766116800)}"

for f in fuck fuck-gui fuck-static; do
  [ -x "$DIST/$f" ] || { echo "missing $DIST/$f (run scripts/build-linux-wsl.sh first)"; exit 1; }
done

rm -rf "$STAGE" && mkdir -p "$STAGE"/DEBIAN
chmod 755 "$STAGE" "$STAGE/DEBIAN"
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
DOC="$STAGE/usr/share/doc/fuck-compressor"
install -Dm644 "$ROOT/README.md" "$DOC/README.md"
install -Dm644 "$ROOT/docs/linux.md" "$DOC/linux.md"
install -Dm644 "$ROOT/docs/packaging.md" "$DOC/packaging.md"
gzip -9n "$DOC/README.md" "$DOC/linux.md" "$DOC/packaging.md"

cat > "$DOC/copyright" <<'CPY'
Format: https://www.debian.org/doc/packaging-manuals/copyright-format/1.0/
Upstream-Name: fuck-compressor
Source: https://github.com/luojinghao6-art/fuck-compressor

Files: *
Copyright: 2026 luojinghao6-art
License: PolyForm-Noncommercial-1.0.0
 # PolyForm Noncommercial License 1.0.0
 .
 <https://polyformproject.org/licenses/noncommercial/1.0.0>
 .
 Required Notice: Copyright 2026 luojinghao6-art (https://github.com/luojinghao6-art)
 .
 ## Acceptance
 .
 In order to get any license under these terms, you must agree to them as both strict obligations and conditions to all your licenses.
 .
 ## Copyright License
 .
 The licensor grants you a copyright license for the software to do everything you might do with the software that would otherwise infringe the licensor's copyright in it for any permitted purpose.  However, you may only distribute the software according to [Distribution License](#distribution-license) and make changes or new works based on the software according to [Changes and New Works License](#changes-and-new-works-license).
 .
 ## Distribution License
 .
 The licensor grants you an additional copyright license to distribute copies of the software.  Your license to distribute covers distributing the software with changes and new works permitted by [Changes and New Works License](#changes-and-new-works-license).
 .
 ## Notices
 .
 You must ensure that anyone who gets a copy of any part of the software from you also gets a copy of these terms or the URL for them above, as well as copies of any plain-text lines beginning with `Required Notice:` that the licensor provided with the software.  For example:
 .
 > Required Notice: Copyright Yoyodyne, Inc. (http://example.com)
 .
 ## Changes and New Works License
 .
 The licensor grants you an additional copyright license to make changes and new works based on the software for any permitted purpose.
 .
 ## Patent License
 .
 The licensor grants you a patent license for the software that covers patent claims the licensor can license, or becomes able to license, that you would infringe by using the software.
 .
 ## Noncommercial Purposes
 .
 Any noncommercial purpose is a permitted purpose.
 .
 ## Personal Uses
 .
 Personal use for research, experiment, and testing for the benefit of public knowledge, personal study, private entertainment, hobby projects, amateur pursuits, or religious observance, without any anticipated commercial application, is use for a permitted purpose.
 .
 ## Noncommercial Organizations
 .
 Use by any charitable organization, educational institution, public research organization, public safety or health organization, environmental protection organization, or government institution is use for a permitted purpose regardless of the source of funding or obligations resulting from the funding.
 .
 ## Fair Use
 .
 You may have "fair use" rights for the software under the law. These terms do not limit them.
 .
 ## No Other Rights
 .
 These terms do not allow you to sublicense or transfer any of your licenses to anyone else, or prevent the licensor from granting licenses to anyone else.  These terms do not imply any other licenses.
 .
 ## Patent Defense
 .
 If you make any written claim that the software infringes or contributes to infringement of any patent, your patent license for the software granted under these terms ends immediately. If your company makes such a claim, your patent license ends immediately for work on behalf of your company.
 .
 ## Violations
 .
 The first time you are notified in writing that you have violated any of these terms, or done anything with the software not covered by your licenses, your licenses can nonetheless continue if you come into full compliance with these terms, and take practical steps to correct past violations, within 32 days of receiving notice.  Otherwise, all your licenses end immediately.
 .
 ## No Liability
 .
 ***As far as the law allows, the software comes as is, without any warranty or condition, and the licensor will not be liable to you for any damages arising out of these terms or the use or nature of the software, under any kind of legal claim.***
 .
 ## Definitions
 .
 The **licensor** is the individual or entity offering these terms, and the **software** is the software the licensor makes available under these terms.
 .
 **You** refers to the individual or entity agreeing to these terms.
 .
 **Your company** is any legal entity, sole proprietorship, or other kind of organization that you work for, plus all organizations that have control over, are under the control of, or are under common control with that organization.  **Control** means ownership of substantially all the assets of an entity, or the power to direct its management and policies by vote, contract, or otherwise.  Control can be direct or indirect.
 .
 **Your licenses** are all the licenses granted to you for the software under these terms.
 .
 **Use** means anything you do with the software requiring one of your licenses.
CPY
chmod 644 "$DOC/copyright"

cat > "$WORK/changelog" <<CHG
fuck-compressor ($VER) unstable; urgency=medium

  * Initial packaged release: CLI fuck, GUI fuck-gui (eframe, X11/Wayland),
    static musl CLI fuck-static; .fuck container (LZC / FCM / FCM-Lite,
    XChaCha20-Poly1305 + Argon2id), zip / tar / tar.gz support; desktop entry,
    MIME type application/x-fuck-archive, hicolor icons 16-512.

 -- $MAINT  $(date -u -d "@$SOURCE_DATE_EPOCH" '+%a, %d %b %Y %H:%M:%S +0000')
CHG
gzip -9n -c "$WORK/changelog" > "$DOC/changelog.Debian.gz"
chmod 644 "$DOC/changelog.Debian.gz"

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

# md5sums（lintian 要求；路径相对根、不含 ./ 前缀）
( cd "$STAGE" && find usr -type f -print0 | sort -z | xargs -0 md5sum > DEBIAN/md5sums )
chmod 644 "$STAGE/DEBIAN/md5sums"

SIZE_KB=$(du -sk --exclude=DEBIAN "$STAGE" | cut -f1)
cat > "$STAGE/DEBIAN/control" <<CTRL
Package: fuck-compressor
Version: $VER
Architecture: amd64
Maintainer: $MAINT
Installed-Size: $SIZE_KB
Depends: libc6 (>= 2.35), libgcc-s1, libgl1 | libegl1, libxkbcommon0, libxkbcommon-x11-0, libxcursor1, libxi6, libxrandr2, xdg-utils
Recommends: xdg-desktop-portal, fonts-wqy-microhei | fonts-noto-cjk, libwayland-client0
Section: utils
Priority: optional
Description: Fuck压缩 - self-developed compression tool (.fuck, zip, tar)
 Fuck压缩 desktop GUI (fuck-gui) + CLI (fuck) + static musl CLI (fuck-static).
 Self-developed LZC / FCM / FCM-Lite compression engine with its own .fuck
 container (XChaCha20-Poly1305 + Argon2id) and zip / tar / tar.gz support.
CTRL
chmod 644 "$STAGE/DEBIAN/control"

DEB="$DIST/fuck-compressor_${VER}_amd64.deb"
dpkg-deb --root-owner-group -Zxz --build "$STAGE" "$DEB" >/dev/null
echo "deb: $DEB ($(du -h "$DEB" | cut -f1))"

# 便携 tar.gz（含 install.sh，支持 --user 装到 ~/.local）
TOP="fuck-compressor-${VER}-linux-x86_64"
TARW="$WORK/tarroot"; rm -rf "$TARW"; T="$TARW/$TOP"
mkdir -p "$T/bin" "$T/share/applications" "$T/share/mime/packages" "$T/share/icons/hicolor/256x256/apps" "$T/share/pixmaps"
install -m755 "$DIST/fuck" "$T/bin/fuck"
install -m755 "$DIST/fuck-gui" "$T/bin/fuck-gui"
install -m755 "$DIST/fuck-static" "$T/bin/fuck-static"
install -m644 "$ROOT/installer/linux/fuck-gui.desktop" "$T/share/applications/"
install -m644 "$ROOT/installer/linux/fuck-compressor.xml" "$T/share/mime/packages/"
install -m644 "$ROOT/assets/icon/fuck_256.png" "$T/share/icons/hicolor/256x256/apps/fuck.png"
install -m644 "$ROOT/assets/icon/fuck_256.png" "$T/share/pixmaps/fuck.png"
install -m644 "$ROOT/docs/linux.md" "$T/README-Linux.md"
cat > "$T/install.sh" <<'INS'
#!/bin/sh
# Fuck压缩 便携安装脚本：
#   sudo ./install.sh          安装到 /usr/local
#   ./install.sh --user        安装到 ~/.local
set -e
HERE=$(cd "$(dirname "$0")" && pwd)
MODE=system
case "${1:-}" in
  --user) MODE=user ;;
  "") MODE=system ;;
  -h|--help) echo "用法: $0 [--user]   （不带参数装到 /usr/local，需要 root；--user 装到 ~/.local）"; exit 0 ;;
  *) echo "未知参数: $1（用法: $0 [--user]）" >&2; exit 2 ;;
esac
if [ "$MODE" = user ]; then
  [ -n "${HOME:-}" ] || { echo "HOME 未设置" >&2; exit 1; }
  PREFIX="$HOME/.local"
else
  PREFIX=/usr/local
fi
install -d "$PREFIX/bin" "$PREFIX/share/applications" "$PREFIX/share/mime/packages" \
           "$PREFIX/share/icons/hicolor/256x256/apps" "$PREFIX/share/pixmaps"
install -m755 "$HERE/bin/fuck" "$HERE/bin/fuck-gui" "$HERE/bin/fuck-static" "$PREFIX/bin/"
install -m644 "$HERE/share/icons/hicolor/256x256/apps/fuck.png" "$PREFIX/share/icons/hicolor/256x256/apps/fuck.png"
install -m644 "$HERE/share/pixmaps/fuck.png" "$PREFIX/share/pixmaps/fuck.png"
install -m644 "$HERE/share/mime/packages/fuck-compressor.xml" "$PREFIX/share/mime/packages/fuck-compressor.xml"
# desktop 文件直接生成（不走 sed，PREFIX 里的 & # \ 空格 都安全）；Exec 的路径始终双引号
# 包起来（freedesktop Exec 保留字符 & ; $ # 空格 等都要求引号内）
Q="\"$PREFIX/bin/fuck-gui\""
cat > "$PREFIX/share/applications/fuck-gui.desktop" <<DESKTOP
[Desktop Entry]
Type=Application
Version=1.0
Name=Fuck压缩
Name[en]=Fuck Compress
GenericName=压缩工具
GenericName[en]=Archive Tool
Comment=自研压缩引擎（.fuck / zip / tar / tar.gz）
Comment[en]=Self-developed compression engine (.fuck / zip / tar / tar.gz)
Exec=$Q %F
TryExec=$PREFIX/bin/fuck-gui
Icon=fuck
Terminal=false
Categories=Utility;Archiving;Compression;
Keywords=fuck;compress;archive;zip;tar;压缩;解压;打包;
StartupNotify=true
StartupWMClass=fuck-gui
MimeType=application/x-fuck-archive;
DESKTOP
chmod 644 "$PREFIX/share/applications/fuck-gui.desktop"
# 尽力刷新桌面/图标/MIME 缓存（没有相应工具就跳过）
command -v update-desktop-database >/dev/null 2>&1 && update-desktop-database -q "$PREFIX/share/applications" 2>/dev/null || true
command -v gtk-update-icon-cache >/dev/null 2>&1 && gtk-update-icon-cache -q -t "$PREFIX/share/icons/hicolor" 2>/dev/null || true
if [ -d "$PREFIX/share/mime" ] && command -v update-mime-database >/dev/null 2>&1; then
  update-mime-database "$PREFIX/share/mime" 2>/dev/null || true
fi
echo "installed to $PREFIX/bin: fuck, fuck-gui, fuck-static"
echo "desktop entry: $PREFIX/share/applications/fuck-gui.desktop (icon: fuck, mime: application/x-fuck-archive)"
INS
chmod 755 "$T/install.sh"
TARBALL="$DIST/fuck-compressor-${VER}-linux-x86_64.tar.gz"
tar -C "$TARW" --sort=name --mtime="@$SOURCE_DATE_EPOCH" --owner=0 --group=0 --numeric-owner -cf - "$TOP" | gzip -9n > "$TARBALL"
echo "tar: $TARBALL ($(du -h "$TARBALL" | cut -f1))"

( cd "$DIST" && {
  sha256sum fuck fuck-gui fuck-static
  for f in "fuck-compressor_${VER}_amd64.deb" "fuck-compressor-${VER}-linux-x86_64.tar.gz"; do
    if [ -f "$f" ]; then sha256sum "$f"; fi
  done
} > SHA256SUMS.txt )
