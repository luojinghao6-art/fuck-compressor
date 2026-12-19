# Fuck压缩 Linux 端（x86_64）

2026-12-19 从同一套代码迁出：`fuck`（CLI）与 `fuck-gui`（egui/eframe 桌面 GUI，与 Windows 版同一份 `crates/fuck-gui/src/main.rs`）。构建环境：WSL2 Ubuntu 24.04（x86_64）+ rustc/cargo 1.100.1（rsproxy 镜像）；本机没有真 Linux 桌面，GUI 用 `Xvfb + Mesa llvmpipe`（`LIBGL_ALWAYS_SOFTWARE=1`）配合 `FUCK_GUI_CTL` 自动驱动验证。

## 交付物（`dist-linux/`，SHA-256 见 `SHA256SUMS.txt`）

| 文件 | 说明 | 运行依赖 |
|---|---|---|
| `fuck` | CLI（压缩/解压/列表/信息，全部格式与加密） | glibc ≥ 2.34（Ubuntu 22.04+ / Debian 12+ / Fedora 35+） |
| `fuck-gui` | 桌面 GUI（eframe 0.32 glow 后端，X11 + Wayland） | glibc ≥ 2.35（强引用 `hypotf@GLIBC_2.35`；Ubuntu 22.04 的 glibc 2.35 可用；对 GLIBC_2.39 的 `pidfd_spawnp/pidfd_getpid` 只是**弱引用**，旧 glibc 自动降级）；运行时 dlopen X11/Wayland/xkbcommon/EGL/GL |
| `fuck-static` | musl 全静态 CLI（`static-pie`，零依赖，任意 x86_64 Linux 内核） | 无。musl 静态版 **GUI 不可用**：静态 musl 的 `dlopen` 打不开 X11 库（winit 报 `Dynamic loading not supported`），所以 GUI 发 glibc 动态版 |

`dist-linux/` 在 `.gitignore` 里（不进 git），重新构建用 `scripts/build-linux-wsl.sh`。

**安装包**（见 `docs/packaging.md`）：`scripts/build-linux-deb.sh` 生成 `dist-linux/fuck-compressor_0.4.0_amd64.deb`（装 `/usr/bin/{fuck,fuck-gui,fuck-static}`、`.desktop`、`application/x-fuck-archive` MIME、hicolor 16–512 图标、文档；`sudo dpkg -i` 或 `sudo apt install ./fuck-compressor_0.4.0_amd64.deb`）和 `dist-linux/fuck-compressor-0.4.0-linux-x86_64.tar.gz`（`install.sh` 或 `install.sh --user`）。图标来源 `assets/icon-src.jpg` → `scripts/make_icon.py` → `assets/icon/`。

## 运行时依赖

- CLI：无额外依赖（`fuck-static` 连 libc 都不需要）。
- GUI：一个 X11 或 Wayland 桌面会话 + OpenGL（EGL/GLX）。Ubuntu/Debian 参考：
  `sudo apt install libxkbcommon0 libxkbcommon-x11-0 libxcursor1 libxi6 libxrandr2 libgl1 libegl1`
  - 文件对话框（打开/添加压缩/解压到/另存为）走 `rfd` 的 `xdg-portal` 后端：需要桌面自带 `xdg-desktop-portal`（GNOME/KDE/XFCE 桌面一般已装）；没有 portal 的极简环境里这几个按钮拿不到文件名（自动驱动 `open|path`、`add|path`、`out|path` 不走对话框，不受影响）。
  - 「用默认程序打开」「打开文件夹」调用 `xdg-open`；Linux 没有系统「打开方式…」对话框，GUI 里「打开方式…」等价于默认程序打开。
  - 中文字体自动从 `/usr/share/fonts` 下候选里挑第一个存在的（`fonts-noto-cjk` 的 `NotoSansCJK-Regular.ttc`、`fonts-wqy-microhei`、`fonts-wqy-zenhei`、`DroidSansFallbackFull.ttf`、`fonts-arphic-uming`）。一个都没装时界面中文会显示成方块（西文/图标正常）——装 `fonts-wqy-microhei` 或 `fonts-noto-cjk` 即可。
  - 临时提取目录：`/tmp/fuck-open/<包名>/<相对路径>`（`std::env::temp_dir()`）。

## 代码迁移改动（与 Windows 版共用的同一份源码）

1. `crates/fuck-gui/Cargo.toml`：eframe features 增加 `"x11", "wayland"`（之前 `default-features = false` 只开了 `glow, default_fonts`，Linux 上 winit 直接 `compile_error!("platform not supported")`；Windows 上这两个 feature 无副作用）。
2. `crates/fuck-core/src/zip.rs`：`local_offset_secs()` 增加 unix 实现（`extern "C" localtime_r` 读 `tm_gmtoff`，glibc/musl 结构一致）；原来非 Windows 固定返回 0（UTC）。macOS/其它平台仍回退 0。
3. `crates/fuck-gui/src/main.rs`：
   - `#![cfg_attr(...)]` 的 `windows_subsystem = "windows"` 加 `target_os = "windows"` 条件；
   - `shell_open_default`：非 Windows 改 `xdg-open <file>`；`shell_open_as` 非 Windows 等同默认打开（Windows 仍 `rundll32 OpenAs_RunDLL`）；
   - 「打开文件夹」/状态栏文件夹按钮：抽出 `open_dir_in_file_manager()`，Windows `explorer`，其它 `xdg-open`；
   - `normalize_path()`：Windows 保留 `\` + 小写（大小写不敏感），POSIX 直接用 canonicalize 后的绝对路径（大小写敏感）；
   - `install_fonts()` 候选表加 Linux CJK 字体路径（见上）。
4. 2026-12-19 第 6 轮 QA 追加：预览窗口 `ViewportBuilder::with_app_id("fuck-gui")`（Wayland 下应用归组/图标靠 app_id）；`--version/-V/--help/-h` 直接打印退出（不开窗，写 stdout 失败忽略）；命令行给的坏归档（按扩展名像归档但嗅探失败）走「打不开」弹窗而不是压缩对话框；`xdg-open`/`rundll32`/`explorer` spawn 失败会把错误报出来，Linux 的「打开方式…」不再谎称弹了对话框；`zip.rs` 的 `localtime_r` time_t 按指针宽度选择（64 位 i64，32 位 glibc c_long；musl 32 位仍按 glibc 假设，未支持 32 位）；core `tar_create_bytes` 补 GNU LongLink（单段名 >100 字节或总路径 >255 字节）。打包脚本细节见 `docs/packaging.md`。
5. 没改但需要知道的：解压路径校验（`sanitize_path`：拒绝保留设备名 `CON`/`NUL`…、`:`、尾随点/空格、大小写不敏感冲突）在 Linux 上也照旧执行——比 Linux 本身严格，但能保证同一压缩包在 Windows/Linux 都安全；极少数带 `:` 或尾随空格的 Linux 文件名会被拒。
5. `tar` 写出固定 0644/0755、解压不恢复权限位（原设计，跨平台一致）；GUI 列表「修改时间」仍按 UTC+8 显示（与 Windows 版一致，未改成读本机时区）。

## 构建（WSL）

```bash
# 在 Windows 侧 Git Bash 里（或参考 scripts/build-linux-wsl.sh 的全部步骤）：
wsl.exe -d Ubuntu-24.04 -- bash /mnt/d/claude/fuck/scripts/build-linux-wsl.sh
```
环境变量：`SRC_WIN`（源码根，默认 `/mnt/d/claude/fuck`）、`DIST_WIN`（产物目录，默认 `$SRC_WIN/dist-linux`）、`WORK`（Linux 侧编译目录，默认 `~/fuck`）；同步时排除 `target/ .git/ *.fuck _tmp/ _qa/ dist-linux/ dist-win/`。脚本做的事：apt 装 `build-essential pkg-config curl xvfb libgl1-mesa-dri libegl1 libxkbcommon0 libxkbcommon-x11-0 libxcursor1 libxi6 libxrandr2 fonts-wqy-microhei musl-tools`；rsproxy 装 rustup（stable，minimal）+ `~/.cargo/config.toml` rsproxy sparse 镜像；把源码（排除 `target/.git/*.fuck/_tmp/_qa`）tar 拷到 `~/fuck`；`cargo build --release`（glibc 版）+ `rustup target add x86_64-unknown-linux-musl` + `cargo build --release --target x86_64-unknown-linux-musl`（只拷 CLI）；产物复制到 `/mnt/d/claude/fuck/dist-linux/` 并写 `SHA256SUMS.txt`。（`/mnt/d` 是 9p 盘，直接在里编很慢，所以拷到 WSL 自己的 ext4 里编。）

## 已验证（2026-12-19，WSL Ubuntu 24.04，20 核 / 7GB，Xvfb 1280×800 + llvmpipe）

- `cargo test --release -p fuck-core`（glibc 与 musl 工具链下同源）：unit 35/35、integration 13/13 通过。
- CLI：`c --strategy balanced` 压缩含中文文件名/嵌套目录/随机二进制的目录 → `x` 解压逐文件 SHA-256 一致；`-p secret` 加密压缩/解压；`--format zip` 用 python zipfile 读回日期为本地时区(UTC+8，验证 `localtime_r` 路径)；`--format tgz` 用 `tar tzf` 列目录正常；`fuck-static` 同样跑通（含 zip 本地时间）。
- GUI（`FUCK_GUI_NO_LAUNCH=1 FUCK_GUI_CTL=... xvfb-run ...` 自动驱动）：`READY`；`open` 打开未加密/加密包（`type|secret`+`submit`）列表 rows 正确；`select` 预览文本 / 中文内容（截图核对中文 UI 与文件名全部正常渲染，字体来自 `fonts-wqy-microhei`）/ hex(4096/200000)；`screenshot` 生成 1040×700 PNG；压缩对话框 `add|dir` → `go` 产出 `.fuck` 并自动打开；`open-default` 提取到 `/tmp/fuck-open/t_enc.fuck/src/hello.txt`（140000 字节）。

## 已知限制 / 后续

- 真机桌面（GNOME/KDE/X11/Wayland + 真显卡）未测；Xvfb + llvmpipe 只覆盖了软件渲染路径。Wayland 后端在 WSL 环境没有可用的 compositor，未实测。
- `xdg-desktop-portal` 文件对话框、拖拽（winit DnD）、系统托盘没有在真桌面验证。
- 打包：已有 `.deb`、便携 tar.gz（含 `.desktop` 条目、`application/x-fuck-archive` MIME、hicolor 16–512 图标）；**未做** AppImage/Flatpak、man 手册页、ARM64 / 32 位构建。
- 可选：musl 静态 GUI 若要可用需要把 X11/Wayland 库改成静态链接（当前 winit 只能 dlopen）；或改用旧 glibc（Ubuntu 22.04）容器构建以兼容更老发行版。
- GUI 列表时间显示仍硬编码 UTC+8（与 Windows 版一致）；要不要改成读本机时区看用户意见。
