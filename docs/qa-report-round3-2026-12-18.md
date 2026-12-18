# Fuck压缩 v0.3.0 — 15-agent 评估与修复记录（2026-12-18 第三轮）

15 个 agent：C1 BCJ 正确性 / C2 FCM v3 往返矩阵 / C3 压缩率基准 / C4 二进制专项 / C5 加密与旧版兼容 /
C6 恶意输入与 DoS / C7 CLI 与文档 / C8 随机 fuzz / C9 目录多文件 / C10 v3 源码审查 / C11 构建依赖可移植性 /
C12 兼容格式回归 / C13 性能与内存 / C14 确定性与 BCJ 隔离 / C15 端到端与 UX。产物在 `_qa/c1..c15`（不入库）。

## 总体结果
- 往返：C2 464/464、C1 对抗 BCJ 102/102 + 真实 PE 8/8 + 检测 21/21、C8 300 组随机往返 + 960 次变异 ×2、C9 35 条目目录 4 格式全对。
- 安全性：C5 篡改 77/77 拒、C6 头翻转 320 次 0 panic、路径穿越/大小写/保留名全拒、PAX 溢出回归 0 panic。
- 兼容：C12 全 PASS（大文本 zip/tgz、PAX/GNU、360zip GBK、炸弹、路径安全、BCJ 隔离）。
- 确定性：C14/C8 未加密 payload 逐字节确定、BCJ 只作用于 .fuck、zip/tgz/tar 中 exe 原始字节一致。
- 基准：C3 复现文档 5 语料逐字节一致、Dbin 95.7%、Dtext 22.9%；C4 19 文件二进制目录 fuck 比 360 .7z 小 4.51%、比 zip 小 18.86%；16 PE 合计压到 30.8%。
- 构建：C11 39/39 测试、0 警告（HEAD）、4 直接依赖全 MIT/Apache/BSD、exe 仅系统 DLL。

## 修复清单
1. [中] `--strategy fast` 高压缩比 >16MiB 文件（17MiB 全零）解压被预算误杀（C1）→ 预算按 codec：FCM 512×+4MiB（≤1GiB）、LZC 4096×+64MiB（≤2GiB）、deflate 512×+32MiB（≤4GiB）。
2. [中] FCM 预算仍偏宽（1MiB comp 可声明 1GiB）（C6）→ FCM 乘数 1024→512。
3. [中] 解压非原子：.fuck 明文索引越界/CRC 错、zip 后续条目坏 CRC 会留下已写文件（C5/C6）→ extract_fuck 与 zip_extract 改为先全量校验解码、再统一写盘。
4. [中] BCJ 对 .NET IL-only 程序集为负收益（-1.1~-2%）（C4）→ detect_x86 解析 PE CLR 运行时数据目录（#14），非零则跳过 BCJ。
5. [中] >1GiB 输入 size 策略会走 FCM 但解压端 1GiB 上限无法解（C13）→ 压缩端 >1GiB 跳过 FCM 只用 LZC。
6. [低] 198–285 字节的 v0.1 旧头报 “file too small”（C5/C6/C10/C15）→ 旧格式检测提前到长度检查前。
7. [低] 明文头未用字段（archive_id/nonce_prefix/chunk_size）可随意改（C6）→ 明文头要求规范 0。
8. [低] Windows 保留设备名（NUL/CON/COM1…）与尾随点/空格导致丢数据或别名覆盖（C6）→ sanitize_path 拒绝。
9. [低] size 策略把 -l 传给 LZC 候选与 help 不一致（C11）→ size 彻底忽略 -l（固定 LZC-9）。
10. [低] tar.gz list 用可预测临时文件（C11）→ 改内存解析 tar_list_bytes。
11. [低] size 先跑 LZC-9 再跑 FCM，峰值内存为两者之和（C13）→ 改为 FCM 先跑（表释放后）再 LZC，峰值取 max；FCM 历史缓冲预分配精确容量减少扩容峰值。
12. [低] 文档修正：README 小归档开销（单文件约 360–400B）、FCM 固定表约 50MB、速度 0.4–0.6 MB/s、内存模型；v3 文档草稿残留；help 说明 size=同时 LZC-9+FCM；空归档压缩率显示 “—”；删调试示例 bcjtest.rs；cross_check.py 默认路径。

## 未修/已知限制
- 固实流整条共用一个 codec：混合目录里的随机大文件会被 FCM 撑大约 1.8%（单文件能 store 回退）——需条目级分段（v0.4 方向）。
- BCJ 对个别原生 DLL 仍有 ±1% 小幅负收益（未做逐文件试压择优）。
- 速度：FCM 约 0.4–0.6 MB/s；20MB 文本压缩约 30s（含 LZC-9 候选 ~2s）。
- 内存：20MB 压缩峰值约 132MB（LZC 阶段 prev 表 4×输入主导）、解压约 107MB；1GB 输入约 4–6GB 峰值。
- 错误信息中英混杂、无进度提示、i/t 不显示 filter、明文 t 不校验 payload（设计）。
- 可移植性清单同第二轮（时区 FFI、路径碰撞硬编码 `\`、非 UTF-8 文件名、FCM 固定表、32 位截断）。
