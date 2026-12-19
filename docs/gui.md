# Fuck压缩 Windows GUI（模板 B · 经典工具栏）

代码：`crates/fuck-gui/`（Rust + eframe/egui 0.32 + rfd 0.15，GL 渲染）。
产物：`target/release/fuck-gui.exe`（约 4.7MB，仅系统 DLL + OpenGL）。

## 界面（按模板 B 实现）
- 蓝色标题条（logo + “Fuck压缩 — <压缩包名>” + 版本）
- 菜单行：文件（打开压缩包/添加压缩/退出）· 压缩（开始压缩/解压到/测试）· 查看（刷新/压缩报告/清空）· 工具 · 帮助
- 工具栏：添加压缩（主按钮）/ 解压到… / 查看 / 清空 / 压缩报告 / 测试（自绘图标）
- 位置栏：`此电脑 › <文件名>` 药丸 + 文件/文件夹计数
- 文件表：名称 | 原始大小 | 压缩后 | 节省 | 类型 | 修改时间（zip 显示每文件压缩后与节省；.fuck 固实流只有整包比例，单文件列显示 —）
- 状态栏：进度条（压缩/解压时蓝色跑马灯 + 已用时）+ 状态文本（打开/完成后的 原始→压缩后·节省%·用时）+ 版本
- 空状态：拖拽提示 + 添加压缩/打开压缩包按钮；支持把文件/文件夹直接拖进窗口

## 功能
- 打开/查看：.fuck / .zip / .tar / .tar.gz（自动识别；加密 .fuck 弹密码框；`fuck-gui.exe <archive>` 启动参数直接打开）
- 压缩：「添加压缩」弹选择框（文件可多选 / 文件夹可多选），菜单也单独提供「添加文件…」「添加文件夹…」，拖拽同样支持 → 对话框选格式（.fuck/zip/tar.gz）、方式（标准/快/不压缩）、输出路径、密码（仅 .fuck，二次确认）→ 后台线程运行，UI 不卡
- 解压到…：选目标文件夹；加密包弹密码框
- 测试：解压到临时目录做全量 CRC32+SHA-256 校验后清理
- 压缩报告：格式/版本/加密/编码/文件数/原始/压缩后/节省%
- 字体：启动时加载系统 CJK 字体（Deng.ttf → msyh.ttc → simhei.ttf → simsun.ttc → NotoSansSC-VF）
- 后台任务全部通过 mpsc 回传结果，不阻塞事件循环

## 构建
```
RUSTUP_HOME=D:/rustup CARGO_HOME=D:/cargo cargo +stable-x86_64-pc-windows-gnu build --release -p fuck-gui
```

## 自动化驱动（测试用）
设置环境变量 `FUCK_GUI_CTL=<控制目录>` 后启动，GUI 不激活窗口、不抢焦点；通过 `<ctl>/cmd.txt` 追加命令（open/select/add/go/extract/test/resize/screenshot/state/quit 等），结果写 `<ctl>/log.txt`，截图由 GUI 自身帧缓冲保存 PNG。完整协议见 `docs/gui-autotest.md`。

## 界面更新（H 轮 QA 后）
- 预览面板按需显示：选中文件自动展开（340px），文件夹/清空/点工具栏「隐藏预览」收起；默认宽度下表格恢复 6 列（含 mtime 与本机时区时间）。
- 工具栏：添加压缩 / 解压到… / 解压到当前 / 打开 / 清空 / 压缩报告 / 显示·隐藏预览 / 测试；完成后状态栏右侧出现「打开文件夹」。
- 压缩对话框：格式联动输出后缀、zip 时禁用密码、显示文件数与总大小、输出=输入拒绝、覆盖二次确认。
- 加密包：会话密码记住；错密码在密码框内联中文提示可重试；错误信息中文化。
- 空状态页虚线拖拽区；拖拽悬停遮罩；Esc 关模态框；窗口标题随包名变化；命令行参数支持压缩包（打开）或普通文件/文件夹（直接新建压缩包）。

## 用 Windows 程序打开 / 另存为
- 双击列表里的文件行，或点预览面板上的「用默认程序打开」，会把该文件提取到 `%TEMP%\fuck-open\<压缩包名>\<原始相对路径>` 并用 `ShellExecuteW` 交给 Windows 默认关联程序打开（.txt → 记事本、.png → 照片、.pdf → 浏览器/PDF 阅读器等），状态栏显示"已用系统默认程序打开：文件名"。
- 「打开方式…」调用系统 `OpenAs_RunDLL` 弹出"你要如何打开这个文件"选择程序。
- 「另存为…」把选中文件提取到用户指定位置；菜单 查看→用默认程序打开/打开方式… 同效。
- 加密包使用会话密码解出；文件夹行不触发。
- 环境变量 `FUCK_GUI_NO_LAUNCH=1` 或自动驱动模式（FUCK_GUI_CTL）下只提取不启动外部程序，便于自动测试。

## 文件夹式逐级浏览
- 列表只显示当前目录的直接子项（文件夹在上、文件在下，按名称排序）；顶部位置栏是面包屑：`此电脑 › 包名 › 子目录 › …`，点任意一段可跳回该层。
- 双击文件夹（或选中后按 Enter）进入；双击文件仍是用系统默认程序打开；行首有「..（上一级）」；工具栏「上一级」、Backspace / Alt+← 返回上级。
- 没有显式目录条目的归档（部分 zip）会自动按路径前缀合成文件夹。
- 加密包的会话密码、预览、用默认程序打开、另存为在任意层级都可用。

## 性能优化（惰性预览 + 并行压缩/解压 + 进度）
- **惰性 ArchiveReader（按需解码 + 缓存）**：打开压缩包只读头/索引/段表，不整包解压；预览走按需解码（前缀/全量规则见文末 2026-12-19 小节），「用默认程序打开」/另存为走 core `read_entry_fast` 并行单条目解码（不占共享 reader 锁）。
  - `store` 段：直接从解密后的内存 blob 切片，**秒开**。
  - `LZC` 段：整段解码一次并缓存，之后切片秒开。
  - `FCM` 段：`PartialFcm` 增量解码到目标 offset 为止（解出的前缀留在内存，下次继续往后解；整段解完转缓存）。预览线程带可取消令牌：切换选中文件会立刻取消上一条慢解码（已解出的前缀保留），预览面板显示「正在按需解码 NN% · X / Y …」整条单调进度（见文末 2026-12-19 小节，Y 是本次读取目标字节数）；主线程不阻塞。
  - 二进制非文本/非图片文件若需要解码超过 512 KiB 的 FCM 数据，不自动预览，直接提示体积/耗时（双击或「用默认程序打开」会在后台解码，内部走 `read_entry_fast` 并行单条目解码，不占共享 reader 锁）。
- **SHA-256 换 RustCrypto `sha2`**（CPU 支持时自动 SHA-NI），CRC32 内联查表；252 MB 的 `荣源龙智能截图工具.fuck` 打开（解密校验/段表）由 4.6s 降到 **~0.86s**，9.5 MB 的 `Codex甜味模式破甲软件.fuck` 打开 **~0.03s**。
- **实测（本机 i7-13650HX，FUCK_GUI_CTL 自动驱动）**：
  - `Codex甜味模式破甲软件.fuck`：打开 0.18s；`Codex甜味模式.exe`(25 MB 二进制) 选中后很快给出 hex 预览或提示（取决于段内偏移，代价 >512 KiB 才提示；2026-12-19 修复后该包实测为 hex）；`使用说明.txt` 首次预览 **~1.0s**（解码 246 KB 的 FCM 段），三张 jpg 首次 **~0.08s**，再次预览 ~0.08s；用默认程序打开 txt ~1.9s。
  - `荣源龙智能截图工具.fuck`：打开 0.12–0.18s；但该包为旧版布局，383 个文件挤在 16.6 MB + 6.2 MB 两个 FCM 段里（如 `camera_icon.png` 位于 6.12 MB 深处）：首次预览需按需解到该 offset（约 30s~2min，有进度可取消），同一段缓存后秒开。二进制 dll 等直接提示不预览。
- **FCM 解码器热路径优化**：状态映射改为扁平数组、常数表编译期生成、更新循环展开 + `get_unchecked`、倒数表替代整数除法；与原实现逐位一致（所有旧存档仍可解码，单测 + 旧存档 sha256 校验通过）。
- **均衡档（FCM-Lite，GUI 默认）**：压缩对话框「压缩方式」有四项：`均衡 · 速度快（推荐）`（FCM-Lite，codec 5，快 2.5–3×，体积大 1–7%）、`极限 · 体积最小（FCM）`（codec 3）、`快一点（LZC）`、`不压缩（仅打包）`。自动驱动 `strat|0..3` 对应此顺序；打开 FCM-Lite 段同样走 `PartialFcmLite` 按需解码+缓存+可取消预览。
- **压缩进度 + 并行**：core `compress_cb` 回调（默认 64 KB 节流）驱动状态栏百分比进度条与 `STATE progress=done/total`；size 策略把可压段切成 4 MiB 子块最多 12 线程并行压缩、进度按原子计数上报（8 MB 文本 2×4 MiB：28s、9.41%，对比 1 MiB 分块 10s 但体积 10.72%，为体积优先保留 4 MiB）。LZC-1 探测决定是否跑 LZC-9 候选。
- **解压并行**：`decompress_segmented` 各段并行解码（最多 8 线程，`thread::scope`），整包解压/解压到…时 16 MiB 的 FCM 段不再串行排队。
- 已知限制：单个 FCM 段内部是串行算术编码，无法再拆分并行；旧包中段越大、深处文件首次预览越久。FCM 解码受 46 MB 随机访问表限制（小表实验约 2× 提速但压缩率下降 ~5%，为体积优先未换）。

## 2026-12-19 大文件预览 / 打开修复（进度不再按段重置，前缀预览，并行单条目读取）
- **问题**：预览或双击打开较大文件时，进度按 4 MiB 段来回重置（0→4MiB→0→4MiB），看起来像一直从头重复打开却打不开；单线程解码 46 MiB 条目要 ~2 分钟。
- **进度全局化**：core `FuckLazy::read_range_cb` 把逐段的 `(produced, target)` 换算成整个读取范围的单调进度 `(done, total)`；`read_entry_cb` / `preview_entry_cb` 回调统一为单调 `(本条已解码, 本次读取总字节)`：整条读取时 total 是条目大小，前缀预览时 total 是本次读取目标（如 256 KiB），不是文件总大小。非 FCM 预解码（条目不在段首）的量按 `len * produced.min(off+len) / (off+len)` 比例折算进进度，从 0% 平滑增长而不是卡在 0%。预览面板文案改为「正在按需解码 NN% · X / Y …」并自动换行；状态栏打开/另存的百分比、速度、剩余时间不再倒退。
- **前缀预览**：新增 `ArchiveReader::preview_entry_cb(name, max_bytes, cb)`（返回 `PreviewRead { bytes, complete, total_size }`）。文本/十六进制只解码前 256 KiB（`PREVIEW_PREFIX`），到了前缀就停，不再把整个大文件解出来；条目装得下 `max_bytes` 时照常校验滤波器 + CRC32 + SHA-256（`complete = true`），截断前缀不做校验（文本标「仅显示前 256 KB」，hex 显示「显示前 4096 / 总大小 字节」）。图片（png/jpg/gif/bmp/webp）仍需全量字节来解码。
- **并行单条目读取**：core 新增 `format::read_entry_parallel` / `lib::read_entry_fast(path, name, pw, cb, cancel)`——把条目覆盖的各段用最多 8 线程并行解码（`PartialFcm::ensure_cb` 上报进度；每段只解到条目需要的 `hi` 字节为止），汇总整条单调进度，支持取消。GUI「用默认程序打开」「另存为」改用它（之前是单线程惰性 reader）。实测 46 MiB `rescene.exe`：~115s、进度 0→4MiB→0 循环 → **约 29s、进度 0→48,460,800 单调走完**（CLI 整包解压 26s）。
- **预览选路**（`on_selection_changed`）：先用 `entry_decode_cost_segments(name, want) -> (总代价, 最大单段代价)` 看代价；非文本/图片的二进制（`.ico` 也不再算可预览——没有 ico 解码器）且总代价 > 512 KiB 仍直接提示（秒数按 codec 加权：FCM ≈0.3 MB/s、FCM-Lite ≈0.9 MB/s 单核，`entry_decode_eta_secs`；文案说「会在后台解码后用系统程序打开」）；前缀若以图片魔数开头（如改名 `.dat` 的 PNG）自动改读全量后再解码；总代价 > 2 MiB 且 总/最大单段 ≥ 1.5（并行确有收益）走 `read_entry_fast`，否则走共享惰性 reader 的 `preview_entry_cb`（前缀可缓存）。单个 FCM 段内部仍是串行算术编码，只能靠惰性 reader 缓存已解前缀。
- **测试**：integration 新增 `preview_prefix_progress_and_parallel_read`（5+ MiB 多段 LZC 包：前缀不完整、进度单调、整条校验、并行一致 + 取消）与 `balanced_parallel_and_prefix`（FCM-Lite 段）；`cargo test -p fuck-core --release` 35 + 11 全过（第 5 轮 QA 后新增 `encrypted_multichunk_roundtrip`、`short_header_is_rejected`，现为 35 + 13），`scripts/regression_v2.py`、`scripts/cross_check.py` 全过。GUI 实测：Rescene 包 `rescene.exe` open-default 29s 单调完成；荣源龙旧包 280 KB `TeX-MML-AM_CHTML.js` 选中 ~1.7s 出前 256 KB 文本；`bigsrc.fuck` 测试包 `big.txt`(10.7 MB) 预览 3s 内出截断文本、`pic.png`(1200×900) 图片预览 <0.4s、`big.bin`(6 MB 随机) `<0.4s` hex 4096/6291456。
