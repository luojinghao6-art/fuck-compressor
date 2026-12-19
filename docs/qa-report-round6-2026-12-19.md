# Fuck压缩 第 6 轮 QA 报告（20 agent，2026-12-19）— 图标 / Windows 安装包 / Linux 安装包

测试对象：commit `b7c4863` 的交付物：`dist-win\Fuck压缩-Setup-0.4.0.exe`、`target\release\fuck*.exe`、`dist-linux\{fuck,fuck-gui,fuck-static,*.deb,*.tar.gz}`、`assets/icon/*`、`installer/*`、`scripts/*`。20 个只读 agent 并行；完整报告在 `_qa/round6/aXX/`（gitignore）。结论：**C 级 0 条**；M 级集中在文档/声明/打包脚本/图标兼容，修复后重建提交（见文末）。

## 一、Agent 结论一览

| ID | 方向 | 结论 |
|---|---|---|
| A01 | Windows exe 图标资源/窗口 HICON | 通过：图标组 7 帧 32bpp 与 ico 一致；版本资源 ASCII；ICON_BIG/SMALL 均已设 |
| A02 | Win 安装器功能验收 | 通过：文件/快捷方式/注册表/关联真能打开/卸载零残留；L：`.fuck` 空键、5 段 FileVersion、无 ChangesAssociations |
| A03 | 图标生成器与素材 | 1 M：ICO 全 PNG 帧 .NET 读崩（16–128 应 BMP，256 PNG）；L：从 512 二次缩、圆角无抗锯齿、预览重叠、空图保护 |
| A04 | Win 安装器边界（中文/空格/重装/任务/杀进程） | 无 C；M：跨目录升级且任务不勾时旧快捷方式/关联残留；L：空键、`/Run` 文档错、5 段版本、杀进程无回滚 |
| A05 | .deb 结构/元数据/lintian | M×3：`hypotf@GLIBC_2.35` 但 Depends 写 2.34；tar 的 install.sh 不装 MIME；lintian E（假邮箱域/copyright/changelog） |
| A06 | .deb 装后运行时 | PASS 无 C/M：desktop/MIME/图标/二进制/GUI/卸载重装全过；L：README 过期句、`--version` 开窗、坏 .fuck 弹压缩框、`%F` 只取第一个 |
| A07 | tar.gz / install.sh | 包体干净、--user 正常；M：install.sh 不装 MIME 不刷缓存；L：sed 转义、tar 755、Wayland 不回落、未知参数 |
| A08 | Linux 窗口图标/WM_CLASS | X11 全过（_NET_WM_ICON 256 帧像素一致、WM_CLASS 对得上、gtk-launch 能开包）；M：Wayland 没设 app_id |
| A09 | Linux CLI 回归（1042 断言） | 1032 过、无 C；M：tar 写端不支持 >100B 名/>255B 路径（path too long）；L：DST zip 时间、符号链接静默、umask 权限 |
| A10 | 跨平台归档互通 + 一致性 | 28/28 全过；Setup 重编哈希一致、各二进制一致；无 C/M |
| A11 | 可移植性/打包代码审查 | 无 C；M：glibc 2.35、build.rs 宿主 cfg、install.sh MIME、localtime_r time_t i64 写死；
L：Noto TTC face0 JP、5 段版本、xdg-open 静默、预览重叠、文档过期 |
| A12 | WSL 构建脚本复跑 | `fuck`/`fuck-static` 逐字节可复现，`fuck-gui` 差 3 条 glutin 内嵌路径；M：tar 未排除 dist-win、覆写 SHA256SUMS；L：文档缺环境变量、`--version` 拉 GUI |
| A13 | Windows 打包脚本实跑 | 通过、Setup 3 次编译逐字节一致；M：`docs/linux.md:58` 过期句；L×11（版本段、文档等） |
| A14 | Linux 打包脚本复跑/文档 | 幂等；M×5：重建不可复现（mtime）、umask 027/077 失败、glibc、linux.md 过期句、wsl 脚本覆写 SHA256SUMS |
| A15 | Win GUI 冒烟 | 46/46 全过，无 C/M |
| A16 | Win CLI 回归 + 既有归档 | 两套脚本全过、矩阵 20/20、加密 22/22、既有归档一致；无 C/M |
| A17 | 打包安全/隐私审计 | 图标零元数据、二进制无用户名/邮箱/机器名；M：install.sh sed 未转义（`& # \` HOME 写坏 Exec）；L：tar 权限、文档路径 |
| A18 | Linux 安装版 GUI 端到端 | 8 步全过无 C；M：xdg-open 缺失时静默却报成功、open-as 谎称弹框；L×2 |
| A19 | Win 安装包新用户验收 | 功能全过；M：README/packaging 没写给最终用户的安装/启动/卸载说明；M：命令行快捷方式一闪就没；L×4 |
| A20 | 发布就绪度总台账 | 修完 3 个 M（glibc 2.35、linux.md 过期句、install.sh MIME）即可发 |

## 二、M 级问题与修复（全部已修）

1. **glibc 声明**：`fuck-gui` 强引用 `hypotf@GLIBC_2.35`（其余只有 GLIBC_2.39 弱符号）。→ deb `Depends: libc6 (>= 2.35), ...`；README/docs 改为 GUI glibc ≥ 2.35（CLI 仍 2.34）。
2. **便携 tar.gz 的 `install.sh` 不装 MIME / 不刷缓存** → install.sh 安装 `share/mime/packages/fuck-compressor.xml` 并尽力 `update-mime-database`/`update-desktop-database`/`gtk-update-icon-cache`。
3. **`install.sh` 的 sed 未转义**（HOME 含 `&` `#` `\` 写坏 Exec）→ desktop 改为 heredoc 直接生成，Exec 路径始终双引号；实测普通/空格/`&`/`#` HOME 下 `desktop-file-validate` 全过。未知参数报错 rc=2、HOME 未设报错。
4. **`fuck.ico` 全 PNG 帧**（.NET `System.Drawing.Icon` 读 128/256 抛异常）→ `scripts/make_icon.py` 自写 ICO：16–128 BMP DIB 帧 + 256 PNG 帧；帧直接由 1024 母版缩；底板 4× 超采样抗锯齿；空墨迹报错退出；预览图不重叠。实测 .NET 读 128 正常。
5. **Wayland 没设 app_id** → `ViewportBuilder::with_app_id("fuck-gui")`。
6. **tar/tgz 写端长名报 `path too long`** → `tar_create_bytes` 对放不下 ustar 的路径（单段 >100B 或总长 >255B）自动写 GNU `././@LongLink`（typeflag `'L'`）长名条目；新增 `gnu_longname_roundtrip` 单测（中文长名 + >255B 深路径）；WSL 实测 GNU tar 能解、自读能还原。
7. **`docs/linux.md:58` 过期评测**（「没有做 .deb/desktop/图标，裸二进制」且被打进 deb）→ 改写为已提供 .deb/tar.gz、未做清单；README 已知限制同步（tar 长名、可移植性项）。
8. **`build-linux-wsl.sh` 一重跑就把 5 项 SHA256SUMS 覆写成 3 项** → 按「存在即计入」重算（保留 deb/tar 哈希）；同步排除 `dist-win/`；文档补 `SRC_WIN`/`DIST_WIN`/`WORK`。
9. **deb 打包 umask 敏感**（027/077 下 DEBIAN 目录 0700/750 dpkg-deb 拒收）→ 脚本开头 `umask 022` + 显式 chmod。
10. **deb/tar 重建不可复现** → `SOURCE_DATE_EPOCH`（默认 git 最后提交时间）导出给 dpkg-deb；tar `--sort=name --mtime=@epoch --owner=0 --group=0 --numeric-owner` + `gzip -9n`；两次重建 deb 与 tar.gz 哈希完全一致。
11. **lintian E / 元数据**：Maintainer 换 `seagull <seagull@users.noreply.github.com>`；deb 增加 `/usr/share/doc/.../{copyright, changelog.Debian.gz}`、`DEBIAN/md5sums`；`Installed-Size` 排除 DEBIAN；control 依赖重整（GUI 运行库从 Recommends 提到 Depends，`libwayland-client0` 放 Recommends，fonts/portal 放 Recommends）；描述行宽合规。
12. **tar.gz 权限/顶层目录**：`cp` 改 `install -m`（644/755 固定，不再随 umask）；顶层目录改 ASCII `fuck-compressor-0.4.0-linux-x86_64/`。
13. **开始菜单「Fuck压缩 命令行」一闪就没** → 快捷方式改 `{cmd} /k "<app>\fuck.exe" --help`（WorkingDir={app}）。
14. **Inno 杂项**：`VersionInfoVersion=0.4.0.0`（Setup FileVersion 0.4.0.0，不再是 5 段）；`ChangesAssociations=yes`；`.fuck` 键 `uninsdeletekeyifempty`（卸载不留空键）；实测 lnk Arguments = `/k "…\fuck.exe" --help`。
15. **`fuck-gui --version` 会拉 GUI 阻塞/被当路径** → `main()` 里先处理 `--version/-V/--help/-h`（写 stdout 忽略错误后 exit 0），不开窗。
16. **坏 `.fuck` 命令行参数弹压缩对话框** → 扩展名像归档（fuck/zip/tar/tgz/gz）但嗅探失败的文件也走 `begin_open`，显示「打不开这个压缩包」。
17. **xdg-open/rundll32/explorer 失败静默、Linux 谎称「打开方式」对话框** → `shell_open_default/shell_open_as/open_dir_in_file_manager` 返回 `Result`，失败进「无法打开文件」中文弹窗/状态栏；非 Windows 的 OpenAs 消息改为与默认打开一致。
18. **文档缺最终用户指引** → README 顶部新增「安装与使用（最终用户）」Windows/Linux 两节（安装/启动/卸载/静默参数/SmartScreen/字体/portal）；`docs/packaging.md` 重写并补 QA 修复事实。
19. **`localtime_r` time_t 写死 i64**（A11）→ 64 位 i64、32 位 glibc `c_long`（musl 32 位仍按 glibc 假设，32 位未支持）。
20. **build.rs 宿主 cfg**（A11）→ `winresource` 改普通 `[build-dependencies]`（crate 跨平台可编），build.rs 改查 `CARGO_CFG_TARGET_OS`。

## 三、L 级（记录/未改）

- 跨目录升级且 `/TASKS=""` 旧快捷方式/关联残留、安装被杀无回滚、非管理员无 `/CURRENTUSER` 弹 UAC（Inno 行为，文档记了）；Setup 的 UsedUserAreasWarning 无害。
- `%F` 多文件只打开第一个；`WAYLAND_DISPLAY` 指向失效 compositor 不回落 X11（上游）；预览面板 880×560 深路径重叠、Noto TTC face0 是 JP、zip DST 夏季差 1 小时、符号链接静默跳过、解压不恢复权限/mtime、`fuck-gui` 内嵌 glutin bindgen 路径导致跨路径不可逐字节复现（remap 无效）、`--user` 没有卸载脚本。
- 未做：代码签名（SmartScreen）、AppImage/Flatpak/ARM64/32 位、man 页、管理员提权模式安装实测、Wayland 真机桌面。

## 四、修复后复验（2026-12-19，新产物）

- Windows：`cargo build --release`（含新 ico/png、tar、GUI 改动）+ `cargo test -p fuck-core --release` 36 + 13 全过（新增 `gnu_longname_roundtrip`）；ISCC 重编 Setup（4,619,872 B，SHA-256 `547841F2CDC43DC68C0B81B8D9F41BB851E1490EB046C0DB7A4986B229C6D69E`）；静默 `/CURRENTUSER` 安装→卸载 exit 0，`fuck-gui.exe` FileVersion 0.4.0、Setup FileVersion 0.4.0.0、命令行 lnk = `cmd.exe /k "<app>\fuck.exe" --help`。
- Linux：`build-linux-wsl.sh` + `build-linux-deb.sh` 重建；`sha256sum -c` 5/5；两次打包 deb/tar 哈希一致；`umask 077` 构建 OK；`dpkg -i` + `desktop-file-validate` 过；install.sh 在 4 种 HOME（普通/空格/`&`/`#`）validate 全过、`--bogus` rc=2；`fuck-gui --version`/`--help` 正常打印；长名 tar 由 GNU tar 与自身解压还原；Xvfb 自动驱动 `READY/open/select/quit` 正常。
- `_qa/round6/` 约 1.5 GB 测试产物可随时删（报告已汇总到本文件）。
