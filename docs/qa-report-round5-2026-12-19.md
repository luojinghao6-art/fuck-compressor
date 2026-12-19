# Fuck压缩 第 5 轮 QA 报告（20 agent，2026-12-19）

测试对象：commit `a99f206`（大文件预览/打开修复：单调进度、256 KiB 前缀预览、并行单条目读取 `read_entry_fast`）编出的 `fuck.exe` / `fuck-gui.exe`（2026-12-19 10:51）。20 个只读测试 agent 并行，分 20 个方向；各 agent 的完整报告与证据在 `_qa/round5/aXX/`（gitignore）。本轮修复见文末，修复后二进制为 2026-12-19 12:27 版本。

## 一、Agent 结论一览

| ID | 方向 | 结论要点 |
|---|---|---|
| A01 | core 进度单调（GUI 采样 582 条） | 回退 0 / 超分母 0；20/20 产物 SHA 一致；M：改名大图报错；L：段中起始进度 0% |
| A02 | 并行读取正确性（210 项断言） | 188 过，22 失败全是 C1；各策略/格式/BCJ/边界/取消全过 |
| A03 | 取消语义与竞态 | 无 C；M：切目录/TooBig 不取消旧线程、打开前重启预览导致双重并行解码 |
| A04 | 前缀边界（五策略 + 篡改 + BCJ） | 262144/262145 边界、hex、校验全对；确认 C1、改名大图、BM 误判 |
| A05 | zip/tar/tgz 分支（183 GUI + 14 CLI） | 全过；M：改名大图 >256KiB 预览回归 |
| A06 | 加密包路径 | C1 复现并定位 `format.rs:1289`；单块加密包新路径全过 |
| A07 | GUI open-default 大条目 | 46.2MiB 条目单调完成 ~8.7s、SHA 一致；C：最小化截图崩溃；M：busy 回错 |
| A08 | GUI saveas 大条目 | 46MB 条目 13.4s 单调、SHA 一致；7 条目哈希全对；无 C/M |
| A09 | 大文本预览 | 边界/UTF-8/空文件/前缀 0.33s 全过；M：GBK 截断乱码、0% 进度 |
| A10 | 图片预览 | 无 C；img_ext/多格式/40M 上限/Parallel 过；M：0% 进度、BM/GIF89a 误判、改名大图 |
| A11 | 二进制 hex 与 Note | 阈值 512KiB 边界、Note↔hex 切换、BCJ 前缀过；M：ico 无解码器却算可预览 |
| A12 | 荣源龙 252MB 旧包回归 | 打开 0.3s、取消/缓存/前缀保留/open-default SHA 过；C：最小化截图崩溃（复现 100%）；0% 进度 |
| A13 | GUI 视觉与布局（172 张截图） | 新 Loading 文案/chip/各预览态正常；M：880×560 深路径重叠、截图崩溃 |
| A14 | core 代码审查 | 2 M：并行未校验 FCM 流头 `raw_len`（可写出截断数据 + 8×64MiB 预留内存放大）；出错不叫停其他 worker |
| A15 | GUI 代码审查 | 状态机/取消/哈希过；M：0% 进度、改名大图、切目录不取消；C1（范围外） |
| A16 | CLI 回归 + 既有归档 | regression_v2 15/15、cross_check 37/37、CLI 矩阵 168/168、4 归档兼容；无 C/M |
| A17 | 恶意/畸形输入 fuzz（3319 CLI + 98 GUI） | C：4 字节 `FUCK` 文件 panic/abort；M：并行接受 FCM 流头不匹配、前缀缺越界校验 |
| A18 | 性能实测 | 16MiB FCM-Lite 并行 3.2–4.0s vs 单核 11.3–11.8s（3.3–3.6×）；前缀 0.27s；Note 对 FCM-Lite 高估 3–4× |
| A19 | 文档/文案一致性 | 新小节大部分相符；多条旧章节、示例数字、`running` 字段、Note 措辞过时 |
| A20 | 端到端用户旅程 | 非加密全流程通过（9MB 文本预览 0.22s、打开 2.3s hash 一致）；C：加密多块（C1） |

## 二、C 级（全部已修）

### C1 加密 `.fuck` payload > 1 MiB 全路径失败（`3c50424` 遗留，A02/A04/A06/A15/A20）
- 现象：密文由 ≥2 个 1 MiB AEAD 块组成时，预览/打开/另存为/解压/测试与 CLI `x` 全报 `decrypt failed`（GUI 提示密码错误）；单块包正常。旧加密测试样本压缩后 <1 MiB 所以漏检。
- 根因：`format.rs` `payload_blob()` 并行解密把每个线程的密文起点算成 `first * chunk_size`，漏了每块 16 字节 tag；同一处还混用了明文 vs 密文偏移做输出切片。`first * (chunk_size + 16)` 且输出切片用明文偏移 `p_first/p_last`。
- 修复：拆分 `p_first = first*chunk_size`（明文切片）与 `c_first = first*(chunk_size+16)`（密文起点）。新增回归测试 `encrypted_multichunk_roundtrip`（2.6 MB 不可压数据 + 文本，加密后 2.48 MiB → 3 块）。

### C2 4 字节 `FUCK` 文件 panic（A17）
- 现象：文件内容恰为 `FUCK`（或 `<5` 字节）时 `HeaderRaw::parse` 读 `data[4]` 越界 panic/abort（rc 0xC0000409）；CLI `t/i/x` 与 GUI `open` 均中招。
- 修复：`HeaderRaw::parse` 在魔数检查后加 `data.len() < 5 → Err("file too small for header")`。新增测试 `short_header_is_rejected`。复测 `_qa/round5/a17/repro/min_fuck4_abort.fuck`：`错误: fuck: file too small for header`，不再崩。

### C3 最小化窗口时 `screenshot` 命令导致 GUI 崩溃（A07/A12/A13）
- 现象：窗口最小化后 `inner_size()` 为 0×0，eframe/egui_glow `read_screen_rgba` 触发 `panic("chunk size must be non-zero")` → `panic=abort` → 0xC0000409（A07 4 个 dump、A12/A13 各复现）。
- 修复：自动驱动发 `ViewportCommand::Screenshot` 前检查 `vp.minimized.unwrap_or(false)` 与 `inner_rect` 宽高 ≤0；命中原因为“最小化/零尺寸”时写 `SHOT_ERR window minimized/zero-sized, screenshot skipped: <name>` 并跳过。复测：ShowWindow(SW_MINIMIZE) 后发 `screenshot` → `SHOT_ERR`，进程存活；恢复窗口后正常。

## 三、M 级（全部已修）

1. **改名/无扩展名大图预览回归**（A01/A04/A05/A09/A10/A15）：非 `img_ext` 文件只读 256 KiB 前缀，前缀命中图片魔数时交给图片解码器 → `error(图片解码失败…)`。修复：Lazy 分支拿到 `complete == false` 的前缀且 `looks_like_image(prefix)` 时，用 `preview_entry_cb(name, usize::MAX)` 补读全量再解码。复测 `photo.dat`(1.08 MB PNG, 600×600) → `image(600x600)`。
2. **`looks_like_image` 过松**（A04/A10）：`BM` 两字节就把文本判成 BMP、`GIF89a` 同理。修复：PNG 用 8 字节完整魔数；BMP 要求 ≥26 字节、reserved 字段为 0、DIB header size ∈ {12,40,52,56,108,124}。复测 `BMW ...` 文本 → `text(UTF-8,2800,2800)`。
3. **深段条目加载进度卡 0%**（A01/A09/A10/A12/A15）：`read_range_cb` 用 `produced - off`，条目不在段首时 `produced < off` 之前恒 0。修复：段内进度按 `len * produced.min(off+len) / (off+len)` 比例折算（`u128` 防溢出），单调且结尾精确到 `total`。复测荣源龙 `logs/chat_debug.log`（行号 227）1.2s 时面板显示「正在按需解码 30% · 12.7 KB / 42.5 KB …」。
4. **切到目录 / >48 MiB 条目时旧预览线程不取消**（A03/A15）：`on_selection_changed` 的目录、TooBig、reader 未就绪分支补上 `preview_cancel.take()` 置 true。
5. **打开/另存为前先重启预览导致双重并行解码**（A03）：`open_entry_with_system` / `spawn_save_entry` 入口先 `reset_preview()`（取消预览线程），不再让预览的 `read_entry_fast` 与提取的并发跑。
6. **并行读取不校验 FCM/FCM-Lite 流头 `raw_len`**（A14/A17）：`decode_segment_cb` 在构造解码器前先比对 `piece[..8] == seg.raw_len`（不一致即 `Err("segment raw length mismatch")`），构造后再复核 `pf.raw_len()`；同时把 `PartialFcm::new` / `PartialFcmLite::new` 的未信任 `pred.buf.reserve(raw_len.min(64<<20))` 降到 1 MiB，消除 8 线程 ×64 MiB 的内存放大。复测 `_qa/round5/a17/repro/parallel_accepts_hdr_max.fuck`：CLI `x` 报 `fcm-lite: declared size … exceeds limit`，GUI 另存为报错不再写出截断文件。
7. **worker 出错不叫停其余 worker**（A14/A02/A03）：`read_entry_parallel` 新增 `aborted` 原子标志，首个错误置位后其他 worker 在循环头 / FCM 回调 / 取消分支退出；`first_err` 优先返回。
8. **出错/取消仍上报假 100%**（A06/A08/A14）：reporter 线程结束时的最后一次回调改为实际 `done_bytes`，不再无条件 `cb(total,total)`。
9. **`preview_entry_cb` 前缀路径缺整条范围校验**（A17）：读前缀前先校验 `stream_offset + size <= Σ seg.raw_len`，伪造越界条目不再返回 CRC 无效的前缀。复测 `_qa/round5/a17/repro/prefix_oob_claims.fuck` 的 `lie.txt` → `error(压缩包不完整或已损坏)`。
10. **`.ico` 被算作可预览但无 ico 解码器**（A11）：`previewable` 去掉 `ico`（归二进制 hex/Note）；`svg` 仍保留（文本形式）。复测 `icon.ico` → `hex(4096/5006)`。
11. **截断 GBK 文本乱码**（A09）：`decode_text` 在 GBK 解码出现替换字符且 `truncated` 时，丢弃尾部 1–2 字节重试 GBK；回退标签由「文本」改「未知」避免「文本 · 文本」。复测 540 KB GBK 文本 → `text(GBK,139811,384477,truncated)`。
12. **Note 秒数口径**（A11/A18/A19）：新增 `entry_decode_eta_secs`（FCM ≈0.25–0.3 MB/s、FCM-Lite ≈0.9 MB/s 加权，至少 1 秒），Note 文案「会在后台解码后用系统程序打开」（去掉对单段也吹的「并行」）。
13. **自动驱动 busy 报错码**（A03/A07/A08）：`open-default`/`open-as`/`saveas` 在 `busy()` 时记 `ERR busy`（之前落入兜底 `ERR no file selected`）。
14. **杂项**：`clear` 清空 `last_done_dir`/`last_opened`（自动命令与菜单）；自动 `cancel` 关掉密码框时状态改「已取消输入密码」；`read_entry_fast` 非 `.fuck` 分支检查 `cancel`。

## 四、L 级（已处理 / 记录不修）

- 已写进文档修正：`docs/gui.md` 旧章节「正在按需解码压缩段 X / Y」「独立的临时 reader」、Codex「0.06s 提示」示例、回调 total 的准确含义（前缀时是读取目标而非文件大小）、测试数量（35+13）；`docs/gui-autotest.md` 的 `running=true/false`、补 `note(..)`、`ERR busy`、去掉「预热整包解码」说法、补截图最小化跳过；README 并行/已知限制描述。
- 不修（记录）：UTF-16 截断在代理对中间出现 U+FFFD（极少见）；PDF/Office 等二进制在浅层按 `looks_like_text` 可能文本乱码（原有启发式）；40M 像素检查在 `image::load_from_memory` 之后（A10：峰值内存 405–544 MB，列为后续优化）；zip/tar 预览整条读入后截断、不走进度回调、不支持取消（内存中操作、亚秒级）；`active` 单段导致跨段切换丢弃另一段已解前缀；`-o x.zip` 按后缀推断格式、`--dir=` 等号形式不被接受（CLI 既有小问题）；`%TEMP%\fuck-open` 固定路径多实例并发写同一文件会 os error 32（A18 环境干扰）；窗口 880×560 深路径面包屑与计数重叠（老布局）；自动驱动重启会重放 cmd.txt、`cd` 是根相对路径（协议既有行为）；`--strategy balanced` 下注释/文档 0.3 MB/s 的旧 FCM 标定（已改为加权）。

## 五、修复后回归

- `cargo +stable-x86_64-pc-windows-gnu test -p fuck-core --release`：unit 35/35、integration 13/13（新增 `encrypted_multichunk_roundtrip`、`short_header_is_rejected`）。
- `scripts/regression_v2.py`、`scripts/cross_check.py`：全过（见提交说明/终端记录）。
- 手工/自动化复测（2026-12-19 12:27 版 `fuck-gui.exe`）：加密多块包（`_qa/round5/verify/enc.fuck`，2.48 MiB 密文 → 3 块）GUI 错/对密码、截断预览、open-default 产物 SHA 一致；`photo.dat`→image(600×600)、`bmw.txt`→text、`icon.ico`→hex(4096/5006)、`gbk.txt`→text(GBK,…,truncated)；`min_fuck4_abort.fuck` 干净报错；另存为/打开 busy 返回 `ERR busy`；最小化截图 `SHOT_ERR` 不崩；旧包深处条目进度 30% 平滑增长。
