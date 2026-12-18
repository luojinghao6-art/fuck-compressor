# Fuck压缩 v0.2.0 — 15-agent 测试与修复记录（2026-12-18 第二轮）

15 个 agent：B1 FCM往返矩阵 / B2 FCM边界恶意流 / B3 压缩率基准 / B4 性能内存 / B5 加密+FCM / B6 兼容格式回归 /
B7 CLI策略 / B8 恶意输入DoS / B9 随机fuzz / B10 FCM源码审查 / B11 构建依赖可移植性 / B12 目录树 / B13 小文件效率 /
B14 确定性与版本兼容 / B15 端到端与文档。产物在 `_qa/b1..b15`（不入库）。

## 结论概览
- 随机往返 496+300+817 组、fuzz 变异 480+200 个：0 失败、0 panic、0 超时、0 数据不一致。
- B6 兼容格式回归 55/55 通过。B9 并发 32 进程无互扰。确定性通过（未加密 payload 逐字节一致）。
-  Compression: 5 语料 FCM 为 360 .7z 的 80.4–98.7%（文本/源码 80–84%，二进制 98.7%），与 xz -9e 对比 80.9–99.1%。

## 修复清单
1. [High] tar PAX 长度 usize::MAX 溢出绕过边界检查导致切片 panic（B8）→ checked_add + 上限；加回归测试。
2. [High] FCM 解码器流耗尽补 0 → 小流可声明 256MiB 空转（B2/B10）→ 流耗尽直接报错 `fcm: truncated stream`。
3. [Med] 解压预算过宽（256MiB 基线；FCM 1MB/s 与预算不匹配）→ 通用 `comp*256+16MiB`、索引 `comp*64+4MiB`（≤512MiB）、FCM `comp*1024+16MiB`（≤1GiB）。
4. [Med] KDF 上限过大（m 1GiB / t 64 / p 16）→ 收紧为 m≤256MiB、t≤16、p≤8。
5. [Med] `--strategy size` 不总最小：全 0 的 1MB 文件 FCM 742B > LZC 630B（B1）→ size 同时跑 LZC-9 与 FCM 取较小者（store 兜底）。
6. [Med] `looks_incompressible` 对小/中文件采样重叠误判随机数据 → ≤768KB 压全量；>768KB 取头/中/尾三段不重叠 256KB（修随机前缀+文本后缀被误 store）。
7. [Med] 解压非原子 + 目录级大小写冲突漏检（`Sub/x` 与 `sub/y` 静默合并）（B12）→ 解压前全量校验（validate_extract_paths），逐组件大小写冲突检测，失败不落盘。
8. [Med] 旧 v0.1.0 198B 头 .fuck 报“文件损坏”误导（B14）→ 识别旧头并提示“v0.1.0 旧格式存档不兼容，请重压”。
9. [Low] 明文头未用字段可随意改（B2）→ 未加密时 salt/wrap_nonce/wrapped/kdf 参数必须为 0。
10. [Low] zeroize 不全（错误路径 KEK/DEK/子密钥）（B5）→ 补全。
11. [Low] FCM match 模型符号、match 长度种子、>4GiB 位置回绕、Mixer 上下文数、死代码 → 修正/清理。
12. [Low] 编译警告清零（deflate/lzc/main 3 条）；README 全面重写（286B 头布局、FCM 已加入、策略/lzc、旧格式不兼容、内存模型、速度口径）；`--help` 的 -l 语义修正。

## 未修（记录）
- 错误信息中英混杂（B15 中）：底层 core 错误仍为英文。
- 大文件无进度提示（B15）：>1MB FCM 约 1MB/s，CLI 期间无输出。
- 扩展名分组排序在 B13 的合成语料上反而降 5%（未改）。
- 小归档（~100KB）头+索引固定 ~1.4KB，FCM 收益小（未优化）。
- 可移植性清单见 B11（时区 FFI、`\` 硬编码碰撞检查、FCM 固定 34MB 表、32 位截断、非 UTF-8 文件名）。

## v0.3.0 追加
- FCM 加 order-8 + 4 稀疏上下文；新增 bcj.rs（x86 BCJ，无条件变换保可逆）；.fuck 格式升到 version=2（索引条目加 filter 字节）。FCM 固定表：v0.2 约 38MB（34+4.3 APM2），v0.3 约 50MB（46+4.3）。
- 旧 v0.2.x（version=1）存档会报“v0.2.x 旧格式存档不兼容”。
