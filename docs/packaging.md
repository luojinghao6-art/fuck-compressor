# 图标与安装包（Windows / Linux）

最终用户的安装/启动/卸载步骤写在 `README.md` 的「安装与使用（最终用户）」一节；本文档是开发者视角：怎么生成、怎么打包、验收了什么。第 6 轮 20-agent QA 的修复记录见 `docs/qa-report-round6-2026-12-19.md`。

## 统一图标（手绘原图）

- 原图：`assets/icon-src.jpg`（手绘字迹照片缩到 1050×1400，141 KB 入库；无 EXIF/注释/尾随数据）。
- 生成器：`scripts/make_icon.py`（Windows Python + Pillow + numpy；`python scripts/make_icon.py`，任意 cwd 可跑，输出逐字节确定）——
  - 亮度软阈值（LO=78 / HI=128）把墨迹从纸面抠出（深墨色 #141414 附近、带抗锯齿 alpha、清掉低 alpha 噪点），alpha>110 的核心笔画定框留 12% 边距；找不到墨迹时报错退出而不是崩。
  - **暖白圆角方块底板**（#F7F4EE，圆角 210/1024，描边 #D6CFC2；在 4× 画布上画再 LANCZOS 降采样，边缘抗锯齿）+ 墨迹放中间（800/1024）——深色任务栏/面板/托盘里也看得清。
- 产物（`assets/icon/`，全部入库）：`fuck_{16,24,32,48,64,128,256,512,1024}.png`（1024 为母版，各尺寸直接从母版缩）、`fuck.ico`（≈130 KB；**16/24/32/48/64/128 为 32bpp BMP(DIB) 帧**、256 为 PNG 帧——全 PNG 帧会让 .NET `System.Drawing.Icon` 读 128/256 抛异常、16–64 像素错乱）、`fuck_ink_1024.png`（纯透明底墨迹版，备用）。预览图 `_tmp/icon-preview.png`（不提交）。
- 校验：Pillow 读 7 帧齐；.NET `System.Drawing.Icon(fs,128,128).ToBitmap()` 正常 128×128（请求 256 时 GDI+ 回落 128 帧，不抛异常）；PNG/ICO/JPEG 无文本块/EXIF。

### 图标用到哪

| 位置 | 做法 |
|---|---|
| Windows `fuck-gui.exe` / `fuck.exe` 文件图标 + 版本信息 | `crates/fuck-gui/build.rs`、`crates/fuck-cli/build.rs`：`winresource`（普通 `[build-dependencies]`，crate 本身跨平台可编译）+ `if std::env::var("CARGO_CFG_TARGET_OS") == "windows"`（**看目标 OS 而不是 `#[cfg(target_os)]` 的宿主**，交叉编译也对）把 `assets/icon/fuck.ico` 编进 PE 资源；版本信息 ASCII：ProductName `Fuck Compress`、FileVersion `0.4.0`、OriginalFilename `fuck-gui.exe` / `fuck.exe`、LegalCopyright `PolyForm Noncommercial 1.0.0`（`CompanyName` 无） |
| GUI 窗口 / 任务栏图标（Win + Linux） | `main.rs` `load_window_icon()` 用 `include_bytes!("../../../assets/icon/fuck_256.png")` 解码成 `egui::IconData`，`ViewportBuilder::with_icon`；另设 `.with_app_id("fuck-gui")`（Wayland 下 `xdg_toplevel.set_app_id`，窗口归组/图标靠它）。X11 下 winit 会设 `_NET_WM_ICON`（实测 256×256 帧与 `fuck_256.png` 逐像素一致），`WM_CLASS=fuck-gui` 与 desktop 的 `StartupWMClass` 一致 |
| Windows 安装器自身图标 | `installer/windows/fuck.iss` → `SetupIconFile=assets\icon\fuck.ico`、`UninstallDisplayIcon` |
| Windows 快捷方式 / `.fuck` 关联图标 | 快捷方式 `IconFilename: {app}\fuck.ico`；`.fuck` 的 `DefaultIcon = "{app}\fuck.ico,0"` |
| Linux .desktop / 文件管理器 | `installer/linux/fuck-gui.desktop` `Icon=fuck` + hicolor `16x16 … 512x512/apps/fuck.png`、`pixmaps/fuck.png`（256） |
| Linux `.fuck` MIME | `installer/linux/fuck-compressor.xml`（glob `*.fuck` + magic `FUCK`）→ `application/x-fuck-archive` |

## Windows 安装包（Inno Setup 7）

- 工具：Inno Setup 7.1.1 x64 在 `D:\claude\tools\innosetup7\ISCC.exe`（github.com/jrsoftware/issrc releases `is-7_1_1/innosetup-7.1.1-x64.exe` 静默 `/CURRENTUSER /DIR=D:\claude\tools\innosetup7` 装；choco 需管理员、jrsoftware.org 旧下载链接 404）。脚本 `installer/windows/fuck.iss`。
- 构建：`bash scripts/build-windows-installer.sh`（`cargo build --release` + ISCC；任意 cwd 可跑，ISCC 路径可用环境变量 `ISCC` 覆盖；缺 exe/ISCC 出错退出非零）。产物 `dist-win/Fuck压缩-Setup-0.4.0.exe`（约 4.6 MB；gitignore）。重编逐字节可复现（同一源码/ISS 下 3 次编译哈希一致）。
- 安装内容：`fuck-gui.exe`、`fuck.exe`、`fuck.ico`、`README.md`；开始菜单组「Fuck压缩」（GUI / **Fuck压缩 命令行** = `cmd.exe /k "<app>\fuck.exe" --help`，窗口不会一闪就没 / 卸载）；附加任务（默认勾选）：桌面快捷方式、`.fuck` 文件关联；`[Run] postinstall skipifsilent` 装完可勾选启动 GUI（没有 `/Run` 参数那种说法）。
- 关联合并：`PrivilegesRequired=admin` + `PrivilegesRequiredOverridesAllowed=dialog commandline` 支持按用户安装；关联注册表写两套（`Check: IsAdminInstallMode` → `HKCR`，否则 → `HKCU\Software\Classes`；Inno 7 的 `HKA` 在 `/CURRENTUSER` 下被写到 `HKCU\.fuck` 是错的，不用）；`ChangesAssociations=yes`；`.fuck` 键 `uninsdeletevalue uninsdeletekeyifempty`（卸载不留空键）。
- `VersionInfoVersion=0.4.0.0`（之前 `{#MyAppVersion}.0.0` 变 5 段）。Setup exe 自身的 VersionInfo 含中文描述（安装程序可执行文件的 FileVersion 仍是 `0.4.0.0`）；两个被装的 exe 版本资源是 ASCII。
- 实测（`/CURRENTUSER /VERYSILENT /DIR=<临时目录> /TASKS=...`，全部卸载干净）：退出码 0；文件哈希与 `target\release` 一致；快捷方式 TargetPath/Arguments(含 `/k`) /IconLocation/WorkingDirectory 正确；卸载键、`HKCU\Software\Classes\.fuck → FuckArchive → "<app>\fuck-gui.exe" "%1"`、HKCR 合并视图正确；AssocQueryString/ShellExecuteEx 真能用带空格中文路径的 `.fuck` 打开归档；`/TASKS=""` 不建快捷方式/关联但开始菜单组仍建（3 个 lnk）；卸载后目录/lnk/开始菜单/注册表全清；中文+空格安装路径 OK；重复装同目录 OK。
- 已知边角（未改/记录）：跨目录升级且显式 `/TASKS=""`（不勾关联/桌面）时旧目录的快捷方式/关联可能残留指向旧目录、旧安装变成没有卸载入口的孤儿（可手动跑旧目录 `unins000.exe`）；安装中途被强杀无回滚，会留半成品目录和 `%TEMP%\is-*.tmp`；非管理员不带 `/CURRENTUSER` 静默安装会等 UAC；**管理员（UAC 提权）模式未在实际提权环境实测**（当前 shell 非管理员），只是标准 HKCR 写法；无代码签名（SmartScreen 会提示）。

## Linux 安装包（.deb + 便携 tar.gz）

- 构建（WSL Ubuntu 24.04）：
  1. `scripts/build-linux-wsl.sh`：apt 检查/安装（build-essential、xvfb、Mesa、xkbcommon、wqy-microhei、musl-tools 等）→ rsproxy 装 rustup（stable minimal）+ `~/.cargo/config.toml` 镜像 → tar 同步源码到 `$WORK`（默认 `~/fuck`；排除 `target/ .git/ *.fuck _tmp/ _qa/ dist-linux/ dist-win/`；可用 `SRC_WIN`/`DIST_WIN`/`WORK` 覆盖）→ `cargo build --release` → musl 静态 CLI → 拷产物到 `$DIST_WIN` 并按「存在的产物」重写 `SHA256SUMS.txt`（已有 deb/tar.gz 的哈希会保留，不会被 3 项覆盖）→ 打印。
  2. `scripts/build-linux-deb.sh`：`umask 022`；`SOURCE_DATE_EPOCH` 默认取 `git log -1 --format=%ct`；stage 出 DEBIAN+文件树；`dpkg-deb --root-owner-group -Zxz --build`（dpkg 尊重 SOURCE_DATE_EPOCH）；tar 用 `--sort=name --mtime=@epoch --owner=0 --group=0 --numeric-owner` + `gzip -9n`；**同一 EPOCH 两次打包 deb 和 tar.gz 哈希完全一致**；`umask 077` 下也能打。产物 `dist-linux/fuck-compressor_0.4.0_amd64.deb`（3.85 MB）与 `dist-linux/fuck-compressor-0.4.0-linux-x86_64.tar.gz`（5.58 MB），`SHA256SUMS.txt` 5 项。
- .deb 内容：
  - `/usr/bin/{fuck,fuck-gui,fuck-static}`（755）
  - `/usr/share/applications/fuck-gui.desktop`（`Exec=/usr/bin/fuck-gui %F`、`TryExec=/usr/bin/fuck-gui`、`Icon=fuck`、`Categories=Utility;Archiving;Compression;`、`MimeType=application/x-fuck-archive;`、`StartupWMClass=fuck-gui`；`desktop-file-validate` 通过）
  - `/usr/share/mime/packages/fuck-compressor.xml`（仅 `application/x-fuck-archive` 一个类型）、`/usr/share/icons/hicolor/{16x16,24x24,32x32,48x48,64x64,128x128,256x256,512x512}/apps/fuck.png`、`/usr/share/pixmaps/fuck.png`
  - `/usr/share/doc/fuck-compressor/{README.md.gz, linux.md.gz, packaging.md.gz, copyright, changelog.Debian.gz}`
  - `DEBIAN/{control, postinst, postrm, md5sums}`（postinst/postrm 755，静默跑 `update-desktop-database`/`gtk-update-icon-cache`/`update-mime-database`，有才跑）
  - control：`Maintainer: seagull <seagull@users.noreply.github.com>`；`Depends: libc6 (>= 2.35), libgcc-s1, libgl1 | libegl1, libxkbcommon0, libxkbcommon-x11-0, libxcursor1, libxi6, libxrandr2, xdg-utils`；`Recommends: xdg-desktop-portal, fonts-wqy-microhei | fonts-noto-cjk, libwayland-client0`；`Installed-Size` 不含 DEBIAN 自身。**注意 `fuck-gui` 强引用 `hypotf@GLIBC_2.35`，所以 GUI 最低 glibc 2.35（Ubuntu 22.04+）；纯 CLI `fuck` 仍只要 2.34，`fuck-static` 零依赖。**
- 便携 tar.gz：顶层 `fuck-compressor-0.4.0-linux-x86_64/`（ASCII），`bin/{fuck,fuck-gui,fuck-static}`(755)、`share/{applications/fuck-gui.desktop, mime/packages/fuck-compressor.xml, icons/hicolor/256x256/apps/fuck.png, pixmaps/fuck.png}`(644)、`README-Linux.md`(644)、`install.sh`(755)。`install.sh`：`--user` → `$HOME/.local`、`--system`/无参 → `/usr/local`、`-h`、未知参数报错 rc=2、HOME 未设报错；装二进制、图标、**MIME xml**（之前漏了）；desktop 用 heredoc 直接生成（**不再 sed**，HOME 含 `&` `#` `空格` 都安全，Exec 路径始终双引号）、尽量刷新 desktop/icon/mime 缓存；没有卸载脚本（README 写了手删哪些文件）。
- 实测（WSL Ubuntu 24.04）：`desktop-file-validate` 通过；`dpkg -i` 成功、`dpkg -L` 44 条路径全在、`sha256sum -c SHA256SUMS.txt` 5/5；`fuck --version`、`fuck-static --version`、`fuck-gui --version`（`fuck-gui 0.4.0 (Fuck压缩 GUI)`，不再开窗）、`fuck-gui --help`；Xvfb + `FUCK_GUI_CTL` 自动驱动 `READY/open/select/quit` 正常（中文渲染 wqy-microhei）；`globs2`/`mimeinfo.cache`/magic/GTK 图标查找 16–512 全命中；`dpkg -r` 清理干净可重装；tar.gz `--user` 在普通/空格/`&`/`#` HOME 下都装成功；`install.sh --bogus` rc=2；`umask 077` 构建 OK。
- 已知限制：没有 AppImage/Flatpak、man 页、ARM64/32 位包；Wayland 真机未测（WSL 无 compositor；已补 `app_id`）；`WAYLAND_DISPLAY` 指向失效 compositor 时 winit 报错退出不回落 X11（上游行为）；`xdg-open` 未装时 GUI 会报「无法启动 xdg-open」错误（文件已提取到临时目录）；`%F` 多文件参数只打开第一个；解压不恢复权限位/mtime；`fuck-gui` 在 headless 下 `xdg-mime query` 走 `file` 命令可能返 octet-stream（桌面会话正常）。

## 没做 / 注意

- 没有代码签名：Windows SmartScreen 提示未知发布者（需要证书）；Linux 无签名仓库/Apt 源，`SHA256SUMS.txt` 无 GPG 签名。
- 二进制里会带构建机路径（`D:\claude\fuck\target\...`、`/root/.cargo/...` 这类依赖/构建路径，无用户名/邮箱/机器名）；`docs/packaging.md`/README 等文档里写了 `D:\claude\fuck` 路径属仓库惯例。
- 2026-12-19 第 6 轮 QA：20 个 agent（见 `docs/qa-report-round6-2026-12-19.md`）0 个 C，M 级全部修掉后重建；修复后重新验证的哈希：Setup `547841F2…C6D69E`（4,619,872 B），Linux `SHA256SUMS.txt` 见 `dist-linux/`。
