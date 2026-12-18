# FCM-Lite（codec id=5 / balanced）与性能优化记录（2026-12-18）

## 背景
15 个调研 agent 结论一致：旧 FCM 的瓶颈是每 bit 对 12 张 2–4MB 上下文表 + 4.3MB APM2 的随机访存（热工作集约 50MB > 24MB L3），
单靠微优化只能 1.05–1.15×；要数量级提速必须改表布局（nibble 桶）并减少模型。旧 FCM 流逐位兼容保留，新档位用新 codec id。

## FCM-Lite 设计（`crates/fuck-core/src/fcm_lite.rs`）
- 模型：order0 直表（256B）+ 6 个哈希上下文（order 1/2/3/4/6/word，16 字节桶 1 校验+15 nibble 树状态）+ match 模型（8 字节哈希、4 字节回验、长度桶 31）+ bias → 9 输入 mixer（32 组）→ APM1（256×33）→ APM2（8192×33，按 last/c0 低 5 位）→ 12-bit 算术编码。
- 内存约 8.1MB：tabs 64K+512K+1M+1M+2M+1M=5.56MB、mt 2^19×u32=2MB、APM2 0.54MB、其余 <0.1MB。
- 哈希桶：每 nibble 开始时对每个上下文做一次 hash(base, c0) 定位 16B 元素（校验不符则清零重建），4 个 bit 的 nibble 树状态在同一缓存行内顺序读写；每字节每上下文 2 次随机行访问（旧 FCM 每 bit 一次 = 8 次）。
- 流格式与 FCM 相同：[raw_len u64 LE][4B 初始码][算术码流]；`PartialFcmLite` 提供与 `PartialFcm` 相同的 ensure/ensure_cb/slice/into_data 接口，ArchiveReader 惰性预览、取消、缓存全支持。
- 接入：`Strategy::Balanced`（`--strategy balanced|bal|lite|fcm-lite`）；GUI 默认「均衡 · 速度快（推荐）」；若 LZC-1 探测显著优于 FCM-Lite 则再比 LZC-9 取小。解压预算按 FCM 同类计（comp×128+68MiB，raw 合计 ≤1GiB）。

## 实测（i7-13650HX，注意电池「办公」电源计划下 CPU 频率波动可达 3–4×，以下为安静状态下的背靠背对比）
| 样本 | FCM | FCM-Lite | 体积 | 加速 |
|---|---|---|---|---|
| 8MB 源码 2×4MiB 并行 | 789,185B (9.41%) 压 5.37s 解 5.21s | 797,453B (9.51%) 压 1.94s 解 1.97s | +1.05% | 2.7× |
| 355KB 源码 单线程 | 58,281B (16.39%) 526ms | 61,069B (17.18%) 175ms | +4.8% | 3.0× |
| 710KB PE exe 单线程 | 279,659B (37.13%) 1293ms | 298,887B (39.68%) 409ms | +6.9% | 3.2× |

试过的取舍：FCM-Lite 表整体 +1 bit（总内存 14MB）仅换来 0.05 个百分点体积（17.07→17.02%），不值得，未采用；
全 FCM 的表缩到 2^18 以下只快 ~1.6×，未采用。

## 其它改动（同批）
- payload 加密块并行解密（`format.rs::payload_blob`）：1MiB 块各自 nonce/AAD，`thread::scope` 最多 8 线程写入预分配输出的互不重叠切片；`expected_blob = comp_len + chunks*16` 精确校验截断/尾随。
- CRC32 → `crc32fast`（PCLMULQDQ），`Crc32` 增量接口保持。
- 解压并行 `decompress_segmented` 保持最多 8 线程（旧多段包收益）；压缩并行 4MiB 块最多 12 线程（保留体积优先的块大小：实测 1MiB +1.31pt / 2MiB +0.56pt）。
- 生效的旧流兼容优化（前一轮）：FCM 常量表、扁平 StateMap、RATE_TABLE、展开更新；sha2 SHA-NI；惰性 ArchiveReader + PartialFcm + 取消/进度。

## 仍未做（agent 建议，按收益）
- 极限档 FCM 的 nibble 桶改造（保持原压缩率需要新流）；x86 完整 32 位 BCJ / ARM64；锚点字典跨块继承；压缩取消/暂停；旧包 repack 优化；PGO。
