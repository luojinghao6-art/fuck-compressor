# Fuck压缩 (.fuck) 自研算法前期调研汇总（15 agent）

日期：2026-12-18　状态：调研完成，待定稿实现

## 一、目标约束

- Rust 实现；输出 Windows exe、Linux 桌面 + 终端 CLI、Android APK、iOS ipa。
- 容器后缀 `.fuck`；头部包含解密所需元数据（算法 ID、KDF 参数、salt、nonce、wrapped DEK），不含明文密钥。
- **核心目标：压缩后体积尽可能小**（size 优先为默认档）。可选加密，不影响压缩率。
- 算法必须**自研**：只借鉴公开论文/格式文档的思想，不抄 GPL 代码；对照实现（xz/zstd/7z 等）只作 benchmark oracle 与解码对拍，不链接进产品。
- 基准对比：Windows 自带 ZIP、360 压缩（内核=7z.dll 26.03，默认 ZIP 标准档）、7-Zip -mx=9 作硬标尺。

## 二、压缩率档位参考（调研汇总数字）

enwik8 (100MB, bpb):
| 方案 | 大小 | 速度/备注 |
|---|---|---|
| gzip | ~36.5MB (2.92) | 快 |
| zstd -19/22 | ~25.4MB (2.03-2.07) | |
| xz -9e / 7z LZMA2 mx9 | 24.83MB / 24.80MB (1.99) | 解压 50-120MB/s |
| 7-Zip PPMd o32 | 21.55MB (1.71) | 解压慢几十倍 |
| bzip3 | ~20.7MB (1.66) | |
| lpaq1 -6 / lpaq9m | 20.08MB / 17.96MB (1.44-1.52) | ~0.4-1.15MB/s |
| paq8px | 15.85MB (1.27) | 0.3KB/s, 28GB |
| cmix v21 | 14.62MB (1.17) | 1.5KB/s, 30GB |
| nncp / ts_zip | 14.92 / 13.83MB (1.11-1.19) | 需 GPU |

Silesia (211MB):
| 方案 | 大小 | 相对 7z |
|---|---|---|
| 7-Zip -mx9 | 48.79MB | 1.00 |
| PPMd (o16, 256MB) | 47.02MB | 0.96 |
| bzip3 / bsc | ~22-23% (与 xz 相当~更小) | 文本/XML/源码好，二进制差 |
| lpaq1 -6 | 43.01MB | 0.88 (-12%) |
| zpaq -m4 / -m5 | 42.63 / 39.11MB | 0.87 / 0.80 |
| paq8px -12L | 27.54MB | 0.56 |
| cmix+precomp | 28.26MB | 0.58 |

关键事实：
- 熵编码器本身（算术 vs rANS vs tANS）差异 <0.1%；差距全在**模型**。
- PPMd 在纯文本/词典上比 LZMA2 小 15-25%，源码打平，二进制输。
- BWT+CM（bzip3 思路）在文本/XML/源码/日志上比 LZMA 小 10-15%。
- CM（context mixing）在 1-5MB/s 档位可比 LZMA 小 12-25%；再往下每省 1% 速度掉一个数量级、内存加 GB。
- 7-Zip LZMA 纯调参增益 <1%（1GB 字典只省 0.5%）。
- 解压与压缩对称（CM）；移动端是体验瓶颈。

竞品实测：
- Win11 资源管理器 ZIP：zipfldr.dll 固定 Deflate 中档（≈zlib 5），无固实无加密。
- Win11 tar.exe：bsdtar/libarchive，能写 zip/7z(LZMA 8MB 非固实)/tar.*，弱。
- 360压缩 4.0.0.1600：内核 7z.dll 26.03；CLI `360zip.exe -ar <src> <dst.zip|.7z>`、`-x <pkg> <dir>`；`-ar` 结果与 `7z -mx=5` 逐字节相同，`-mx=9` 被忽略，退出码反为 1；极限档只能 UI 自动化。
- 7-Zip 26.06 x64：mx5 字典 32M，mx7 128M，mx9 256M，fb=64 mc=48 bt4；PPMd mx9 = o32/256M。
- WinRAR 7.30 RAR5 -m5 字典 32MB 起最大 64GB，闭源。
- NanaZip = 7-Zip fork + Zstd/Brotli/LZ4；Bandizip `bz.exe`；PeaZip 前端。

## 三、自研算法路线（三层）

### 主力算法 V2：FCM（Fuck Context Mixing，逐位上下文混合）— 对标 0.82~0.88× 7z
数据流：固实流 → 可选预处理 → 历史环形缓冲 + 多级哈希 → 逐 bit：
1. 12~16 路上下文模型：order 1/2/3/4/6/8、稀疏、word(小写)、记录列；每路 bit-history 状态表 → StateMap 出 12-bit 概率。
2. LZP / match model：order 6-8 及长距 16-24，4-way 桶；按匹配长度/已配 bit 数/距离桶查 StateMap；断裂后保留预测字节继续喂上下文（PAQ9A 思路）。
3. stretch 成 logit → 单层 logistic mixer（256~1024 组权重，按 bitpos/c0/长度桶/距离桶/预测一致性选组）→ 2 级 APM/SSE 校准。
4. 二进制算术编码（LZMA 式 range coder：u64 low / u32 range / carry cache，位精确）。
5. 全定点整数（禁 f32/f64，stretch/squash 全查表），保证 x86/ARM 跨平台逐位一致。
内存分档：8/32/64/128/256MB；桌面 1-5MB/s；手机大核 0.3-1MB/s 用 27-51MB 档。

### 快档 V1：LZC（自研 LZ77 + rep + 最优解析 + range coder）
- 12 状态机、rep0-3、posState 分表、literal 上下文（lc/lp/pb 或 12-bit 哈希）；DP 最优解析（地平线 4-8KB），价格表迭代两轮。
- 匹配器：主档 N 路桶 hash；极限档 BT4；suffix array 仅离线极限。
- 目标 ≈1.00~1.03× 7z -mx9，压 2-5MB/s、解 50-100MB/s。V1 的另一意义：作为 FCM 之前先把容器/固实/预处理器/解码框架跑通。

### 候选分支（按内容试压取最小）
- BWT-CM（文本/XML/源码/日志）：LZP → 自写 SA-IS BWT → 二值算术 + 简化 2 阶上下文混合（自写，不抄 LGPL bzip3）；块 4-32MB；内存峰值 6×块。
- PPM（文本/词典）：order 6-12、SEE、信息继承、exclusion；可与 BWT 二选一在 v2 后期做。
- Store：高熵文件（jpg/png/mp4/zip/apk 魔数）直接存。
- 预处理滤波器（按 ROI）：x86 E8/E9 BCJ、ARM64 BCJ、del/音频/浮点 delta、词替换字典（自写 XWRT 思路）、结构化列拆分（仅日志/JSON/CSV，可选）、precomp/reflate（高复杂，v3 可选）。
- 字典：小文件预训练字典（COVER/fastCover 思路）作为块 prefix 或随归档存储。

### 归档层
- 固实块 64MB 默认（fast 16MB / max 256MB），字典 32-128MB；按【扩展名→内容指纹相似度】排序聚簇。
- FastCDC 去重：min 2KB / avg 8KB / max 64KB，Gear 滚动哈希，NC2 归一化；<4KB 文件整文件哈希；块指纹 BLAKE3-128，完整性 BLAKE3-256。
- 每文件最多跨 2 个固实块；索引分块表/chunk 表/文件表，footer 存索引偏移；索引整体压缩，可加密。
- 块头记录：codec id、filter id/参数、原始长度、字典 id、BCJ 类型、CRC；坏块隔离。

### 决策策略（自动选择）
- 默认 `size`：每块试压 {store, LZC, FCM, BWT-CM} 取最小（可采样预判 + 小文件规则）。
- `balanced`：LZC/FCM-小内存档；`speed`：LZ77+tANS/Huffman（LZFSE 思路）。
- 加密决策：有 AES-NI/ARM 加密扩展→AES-256-GCM，否则 XChaCha20-Poly1305；头+文件名加密（填充对齐）；先压缩后加密。

## 四、目标数字（相对 7-Zip 26.06 -mx9，Silesia）

- v1 LZC：1.00~1.03×，解 50-100MB/s
- v2 FCM：0.82~0.88×，压/解 1-5MB/s，内存 64-256MB 档
- v3 极限：0.62~0.70×（加 BWT/PPM/预处理/更多模型），0.1-0.5MB/s，内存 1-8GB；手机端不做
- 对 Win 自带 ZIP：文本类预计小 40-60%；对 360 默认 ZIP 同理；对 360 极限(=7z -mx9) 靠 FCM 档赢 12-25%。

## 五、评测方法（落地清单）
- 语料：Silesia 全量、enwik8、linux/gcc 源码 tar、dickens、自建中文集（zhwiki 抽样、中英混排、GBK 一份）。
- 指标四项齐报：压缩后字节、bpb、压缩/解压各自 MB/s、峰值 RSS；多文件用逐文件压缩比几何平均。
- 规范：SHA-256 校验语料；单线程为主多线程另列；进程内计时 + 端到端；至少 5 次取中位数；标注 CPU/OS/命令行。
- 对手命令：7z -m0=lzma2 -mx=9 -mmt=1、xz -9e -T1、zstd --ultra -22、brotli -q 11、WinZIP(Explorer)、360zip -ar（判产物不判退出码；基准前断网防拉起更新）、WinRAR 7.30、NanaZip。
- 输出 CSV + 报告；解压必须逐字节哈希校验。

## 六、合规
- 自研：只看公开格式/论文文档，保留设计与提交历史，CI cargo-deny 依赖清单。
- 可参考思想：LZMA SDK（公有领域）、ZPAQ（公有领域）、lpaq1/paq9a（Matt Mahoney 公有领域发布，仅读思路，代码重写）、libsais（Apache-2.0）。
- 不碰代码：7-Zip 主程序（LGPL）、bzip3（LGPL）、cmix（GPL）。
- 依赖只用 MIT/Apache/BSD/0BSD/PD 且只做 dev-dependencies oracle。

## 七、风险
- CM 解码慢且串行：移动端只给快/小内存档，后台低优先级执行，块间并行。
- 浮点/UB 会跨平台解不开：全定点 + 冻结前往返模糊测试 + 黄金样本对拍。
- 固实大块单点损坏：每块独立校验帧；索引冗余。
- 内存：32-bit 上限 1GB；去重表分片/LRU；哈希表 16 字节桶 64 字节对齐。
- 合规：不抄 GPL 代码；不链接 7z。

## 八、参考来源（汇总）
- Silesia: https://sun.aei.polsl.pl/~sdeor/index.php?page=silesia ; https://mattmahoney.net/dc/silesia.html
- LTCB: https://mattmahoney.net/dc/text.html ; https://mattmahoney.net/dc/dce.html
- lpaq1: http://mattmahoney.net/dc/lpaq1.zip ; https://mattmahoney.net/dc/paq9a.zip
- cmix: https://github.com/byronknoll/cmix ; NNCP: https://bellard.org/nncp/ ; ts_zip: https://bellard.org/ts_zip/
- zpaq: http://mattmahoney.net/dc/zpaq715.zip
- 7-Zip: https://www.7-zip.org/sdk.html ; https://github.com/ip7z/7zip ; Ppmd7.c
- xz format: https://tukaani.org/xz/xz-file-format.txt ; lzma.txt: https://tukaani.org/xz/lzma.txt
- FastCDC: https://www.usenix.org/system/files/conference/atc16/atc16-paper-xia.pdf
- bzip3: https://github.com/kspalaiologos/bzip3 ; libbsc: http://libbsc.com/ ; libsais: https://github.com/IlyaGrebnov/libsais
- precomp: https://github.com/schnaader/precomp-cpp ; reflate: https://github.com/google/reflate
- 360压缩: https://yasuo.360.cn/help.html
- Brotli RFC: https://www.rfc-editor.org/rfc/rfc7932.html ; zstd: https://facebook.github.io/zstd/zstd_manual.html
- LZHAM: https://github.com/richgel999/lzham_codec ; LZFSE: https://github.com/lzfse/lzfse
- Mahoney DCE: https://mattmahoney.net/dc/dce.html ; Hutter Prize: https://hutter1.net/prize/

## 九、补充需求（2026-12-18 用户追加）

除了原生 `.fuck`，还必须能**生成兼容压缩包（zip 等）**并**读取/解压兼容压缩包**。
设计原则：**解耦「压缩算法层(codec)」与「容器层(container)」**。
- 算法层（自研）：LZC、FCM、BWT-CM、PPM、Store、BCJ/Delta/词替换；外加**自研 Deflate**（兼容 zip 必需，同时可用于 precomp）。
- 容器层：fuck（原生，支持全部自研 codec + 加密 + 固实 + 去重）、zip（读/写：Store、Deflate；读另支持 BZip2/Zstd/LZMA 方法若有）、tar / tar.gz（读/写）、7z（只读，需自研 LZMA/LZMA2/PPMd 解码器或先不做，待定）。
- CLI：`fuck c` 默认 .fuck；`--format zip|tar|tgz` 输出兼容包；`fuck x` 按魔数自动识别容器，不靠后缀；`fuck t` 列表。
- zip 输出时算法自动降级为 Store/Deflate，压缩率对比口径需注明（zip 本身的限制）。
