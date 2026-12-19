# 图标与安装包（Windows / Linux）

## 统一图标（手绘原图）

- 原图：`assets/icon-src.jpg`（用户提供的手绘字迹照片，缩到 1050×1400 方便入库；原图另存于 Downloads）。
- 生成器：`scripts/make_icon.py`（Windows Python 3.13 + Pillow + numpy；`python scripts/make_icon.py`）——
  按亮度软阈值把墨迹从纸面抠出来（透明底、深墨色 #141414 附近、带抗锯齿 alpha），按核心笔画裁方形并留 12% 边距，
  放到**暖白圆角方块底板**（#F7F4EE，圆角 210/1024，细描边 #D6CFC2）上保证深色任务栏/面板里也看得清；
  墨迹单独透明版另存 `fuck_ink_1024.png` 备用。
- 产物（`assets/icon/`，全部入库）：`fuck_{16,24,32,48,64,128,256,512,1024}.png`、`fuck.ico`（16/24/32/48/64/128/256 多尺寸，含 256 PNG 帧）、`fuck_ink_1024.png`。
- 预览图：`_tmp/icon-preview.png`（不提交）。

### 图标用到哪

| 位置 | 做法 |
|---|---|
| Windows `fuck-gui.exe` / `fuck.exe` 文件图标 + 版本信息 | `crates/fuck-gui/build.rs`、`crates/fuck-cli/build.rs` 用 `winresource`（仅 `cfg(windows)` 的 build-dependency，Linux 构建不受影响）把 `assets/icon/fuck.ico` 编进 PE 资源；版本信息为 ASCII：ProductName `Fuck Compress`、FileVersion `0.4.0`、OriginalFilename `fuck-gui.exe` / `fuck.exe`、LegalCopyright `MIT License` |
| GUI 窗口 / 任务栏图标（Win + Linux） | `main.rs` `load_window_icon()` 用 `include_bytes!("../../../assets/icon/fuck_256.png")` 解码成 `egui::IconData`，`ViewportBuilder::with_icon`（两平台同一份代码） |
| Windows 安装器自身图标 | `installer/windows/fuck.iss` → `SetupIconFile=assets\icon\fuck.ico`、`UninstallDisplayIcon` |
| Windows 快捷方式 / `.fuck` 关联图标 | 快捷方式 `IconFilename: {app}\fuck.ico`；`.fuck` 的 `DefaultIcon = "{app}\fuck.ico,0"` |
| Linux .desktop / 文件管理器 | `installer/linux/fuck-gui.desktop` `Icon=fuck` + hicolor 主题 `16x16 … 512x512/apps/fuck.png`、`pixmaps/fuck.png`（256） |
| Linux `.fuck` MIME | `installer/linux/fuck-compressor.xml`（glob `*.fuck` + magic `FUCK`）→ `application/x-fuck-archive` |

## Windows 安装包（Inno Setup 7）

- 工具：Inno Setup 7.1.1 x64（`D:\claude\tools\innosetup7\ISCC.exe`，从 github.com/jrsoftware/issrc releases 的 `is-7_1_1/innosetup-7.1.1-x64.exe` 静默 `/CURRENTUSER` 装在 D 盘；choco 需管理员装不上）。脚本 `installer/windows/fuck.iss`。
- 构建：`bash scripts/build-windows-installer.sh`（先 `cargo build --release`，再 ISCC；产物 `dist-win/Fuck压缩-Setup-0.4.0.exe`，约 4.6 MB，gitignore）。
- 安装内容：`fuck-gui.exe`、`fuck.exe`、`fuck.ico`、`README.md`；开始菜单组（Fuck压缩 / Fuck压缩 命令行 / 卸载）；附加任务（默认勾选）：桌面快捷方式、`.fuck` 文件关联；`/Run` 结束后可启动 GUI。
- 关联细节：`PrivilegesRequired=admin` + `PrivilegesRequiredOverridesAllowed=dialog commandline` 支持按用户安装；关联注册表写成两套（`Check: IsAdminInstallMode` → `HKCR`，否则 → `HKCU\Software\Classes`），因为 Inno 7 的 `HKA` 在 `/CURRENTUSER` 下被写到 `HKCU\.fuck`（实测日志，不正确），不能用。
- 实测（`/CURRENTUSER /VERYSILENT /DIR=D:\claude\fuck\_tmp\instest /TASKS=desktopicon,fileassoc`）：退出码 0；文件齐全；桌面快捷方式 `Fuck压缩.lnk` 生成；`HKCR\.fuck → FuckArchive`、`HKCR\FuckArchive\shell\open\command → "<app>\fuck-gui.exe" "%1"`（合并视图可见；cmd 内置 `assoc` 不显示 per-user 关联，但 Shell 走 HKCR 合并视图正常）；图标从 exe 提取为手绘图（`_tmp/exe-icon.png` 核对）。`unins000.exe /VERYSILENT` 卸载后目录、注册表键、快捷方式、开始菜单组全部清干净。管理员（默认 UAC 提权）模式未在本机实测（当前 shell 非管理员），只是标准 HKCR 写法。

## Linux 安装包（.deb + 便携 tar.gz）

- `scripts/build-linux-wsl.sh`（WSL 里编 glibc CLI/GUI + musl 静态 CLI，拷回 `dist-linux/` + SHA256SUMS）
- `scripts/build-linux-deb.sh`（WSL 里打包）→ `dist-linux/fuck-compressor_0.4.0_amd64.deb`（3.7 MB）、`dist-linux/fuck-compressor-0.4.0-linux-x86_64.tar.gz`（5.4 MB）、更新 `SHA256SUMS.txt`。
- .deb 内容：`/usr/bin/{fuck,fuck-gui,fuck-static}`；`/usr/share/applications/fuck-gui.desktop`（`Exec=/usr/bin/fuck-gui %F`，`Icon=fuck`，`Categories=Utility;Archiving;Compression;`，`MimeType=application/x-fuck-archive;`，`StartupWMClass=fuck-gui`）；`/usr/share/mime/packages/fuck-compressor.xml`；`/usr/share/icons/hicolor/{16x16..512x512}/apps/fuck.png` + `/usr/share/pixmaps/fuck.png`；`/usr/share/doc/fuck-compressor/{README.md.gz,linux.md}`；`postinst/postrm` 静默跑 `update-desktop-database` / `gtk-update-icon-cache` / `update-mime-database`（有才跑）。
- control：`Depends: libc6 (>= 2.34), libgcc-s1`；`Recommends: xdg-utils, xdg-desktop-portal, libgl1, libegl1, libxkbcommon0, libxkbcommon-x11-0, libxcursor1, libxi6, libxrandr2, fonts-wqy-microhei | fonts-noto-cjk`。
- 便携 tar.gz：`bin/{fuck,fuck-gui,fuck-static}` + desktop/mime/图标 + `install.sh`（`sudo ./install.sh` → /usr/local；`./install.sh --user` → ~/.local，自动把 desktop 的 Exec 改到该前缀）。
- 实测（WSL Ubuntu 24.04）：`dpkg-deb -I/-c` 正常；`desktop-file-validate` 通过（Categories 原写 `Utility;Archiver;Compression;` 被拒，改 `Utility;Archiving;Compression;`）；`dpkg -i` 安装成功、`/usr/bin/fuck --version` = 0.4.0；安装后的 `/usr/bin/fuck-gui` 在 Xvfb + 自动驱动下 `open`/`select` 预览文本正常；tar.gz 解包后 `install.sh --user` 成功，`~/.local/bin/fuck --version`、desktop 的 Exec/TryExec 改写正确。

## 没做 / 注意

- 没有代码签名：Windows SmartScreen 会提示未知发布者（需要买证书）；Linux 无签名仓库/Apt 源。
- 没有 AppImage / Flatpak / ARM64 包；没有 `.fuck` 自定义图标缩略（文件图标走关联的 `fuck.ico`）。
- Windows 版本信息里不含中文（避免 windres 代码页问题），界面/快捷方式/描述仍是中文。
- `dist-win/`、`dist-linux/` 都在 `.gitignore` 里（产物不进 git；`assets/icon/` 与 `installer/`、脚本、文档入库）。
