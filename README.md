# Fuck压缩 (fuck) v0.2.0 — Windows 版

Rust 自研压缩引擎 + `.fuck` 原生容器 + zip / tar / tar.gz 兼容读写。

## 自研组件（非套壳）

- **FCM（v2 主力，默认 size 策略）**：自研 bit-level 上下文混合 codec（`crates/fuck-core/src/fcm.rs`，全定点整数、跨平台逐位一致）。
  - 字节边界上下文：order 0/1/2/3/4/6 哈希上下文 + word 模型 + match 模型（8 字节哈希、4 字节回验、长度桶）
  - 每 bit：256 状态非平稳 bit-history 表 → 每模型独立 StateMap（22-bit 概率+计数）→ stretch → logistic mixer（32 组：bitpos × match 状态）→ 2 级 APM/SSE → 12-bit 二进制算术编码
  - 内存：表约 34 MB + 历史缓冲（=输入大小）；速度约 0.9–1.2 MB/s（压/解相近）
- **LZC**：自研 LZ77（hash-chain + lazy）+ 自适应二进制 range coder（order-1 literal 上下文、rep0、长度树、距离位树）。`fast` / `lzc` 策略使用。
- **DEFLATE**：自研 RFC1951 编码器（动态/固定 Huffman + stored，package-merge 长度受限 Huffman）+ 解码器，用于 zip / tar.gz 兼容。
- **gzip / CRC32 / SHA-256 / HMAC**：自研。加密用 RustCrypto `chacha20poly1305`（XChaCha20-Poly1305）+ `argon2`（Argon2id）+ `getrandom` + `zeroize`，仅此 4 个直接依赖（全部 MIT/Apache/BSD）。
- **ZIP / tar**：自研容器读写（支持读取 PAX path / GNU LongLink / Info-ZIP 0x7075 Unicode 文件名）。

## `.fuck` v1 格式（v0.2 头 286 字节）

```
[286B 头] magic "FUCK" | ver=1 | flags | cipher | kdf(m,t,p) | salt[16] | wrap_nonce[24]
          | wrapped_dek[48] | nonce_prefix[8] | archive_id[16]
          | index_codec + index_comp_len + index_raw_len + index_stored_len + index_comp_sha[32]
          | payload_codec + payload_comp_len + payload_raw_len + payload_stored_len + payload_comp_sha[32]
          | chunk_size | sha256(前 254B)
[index]   索引（lzc/store 压缩；有密码时 XChaCha20-Poly1305 加密，隐藏文件名）
[payload] 固实流（按扩展名排序拼接全部文件）→ FCM / LZC / store 压缩 → 分 1MiB 块 AEAD 加密（有密码时）
```

- codec id：0=store，1=lzc，2=deflate，3=fcm。
- 密码模式：Argon2id(64MiB, t=3, p=1) → KEK；随机 DEK 被 KEK 包裹（随机 24B wrap nonce）；索引/载荷各用 DEK 的 HMAC 派生子密钥。
- 每块 nonce = prefix(8)+块号(8)+0(8)；AAD = sha256(头 body) || kind || 块号 || 总块数（绑定全头，防篡改/重排/截断；头内未用字段须为规范 0）。
- 解压校验：头 sha256、AEAD tag、索引/载荷压缩数据 sha256、每文件 CRC32 + SHA-256。
- 防 DoS：KDF 参数上限（m ≤ 256MiB、t ≤ 16、p ≤ 8）；解压预算（通用 comp×256+16MiB、索引 comp×64+4MiB 且 ≤512MiB、FCM comp×1024+16MiB 且 ≤1GiB）；绝对 raw 上限 16GiB；路径穿越/大小写冲突在写盘前全量校验。
- **不兼容 v0.1.0 的 198 字节旧头**（检测到会提示“旧格式不兼容，请重压”）。

## CLI

```
fuck c <输入...> [选项]                压缩（别名 compress / create）
fuck x <压缩包> [-C 目录] [-p 密码]    解压，默认解到当前目录（别名 e / extract / decompress）
fuck t <压缩包> [-p 密码]              列出内容（别名 list）
fuck i <压缩包>                        查看 .fuck 头部信息（别名 info）
fuck --version | -V | -h | --help

压缩选项:
  -o, --output <路径>     输出文件（默认 第一个输入名.<格式>，已有同名文件会被覆盖）
  --format <fmt>          fuck（默认）| zip | tar | tgz
  -p, --password <密码>   加密（仅 .fuck；Argon2id + XChaCha20-Poly1305）
  --strategy <s>          size（默认，取 LZC-9 与 FCM 中较小者，通常为 FCM）
                          | fast（LZC 级别 3）| lzc（LZC，可配 -l，默认 9）| store（不压）
  -l, --level <1-9>       只对 fast/lzc 策略与 zip/tgz 的 deflate 有效（size/store 忽略）
  以 '-' 开头的文件名用 ./-name 或放在 -- 之后
```

## 基准（3MB 语料，输出含 .fuck 头/索引；v0.2.0 最终构建实测）

| 语料 | v1 LZC | **v2 FCM (size)** | 360 .7z (≈7z -mx5) | 360 .zip | xz -9e | FCM/360.7z | FCM/xz |
|---|---:|---:|---:|---:|---:|---:|---:|
| A 源码混合 3,011,416B | 592,383 | **440,771** | 531,199 | 713,234 | 522,500 | 83.0% | 84.4% |
| B 英文文本 3,001,976B | 793,994 | **566,967** | 705,387 | 828,343 | 701,028 | 80.4% | 80.9% |
| C 二进制混合 2,999,328B | 1,241,384 | **1,099,926** | 1,114,090 | 1,274,762 | 1,110,024 | 98.7% | 99.1% |
| D1 中文 UTF-8 3,128,146B | 985,816 | **723,275** | 857,743 | 1,099,027 | 855,512 | 84.3% | 84.5% |
| D2 中文 GBK 2,421,730B | 919,568 | **735,798** | 828,689 | 1,037,429 | 827,492 | 88.8% | 88.9% |

- 文本/源码类：比 360压缩（7z -mx5 内核）小 11–20%，比 xz -9e / 7z -mx9 小 11–20%；二进制与 xz -9e 基本持平。
- 速度（本机单线程，3MB 语料，含进程启动）：FCM 压/解 2.6–3.6s；LZC fast 0.15–0.24s；LZC -l9 0.37–0.83s；360 .7z 3.1–3.3s。FCM 约为 xz -9e 的 1/3–1/5。
- 详细数据：`docs/v2-fcm-benchmark.md`、`docs/qa-report-2026-12-18.md`；测试脚本 `scripts/cross_check.py`、`scripts/regression_v2.py`。

## 构建（Windows MinGW；本机 MSVC 链接器不可用）

```
RUSTUP_HOME=D:/rustup CARGO_HOME=D:/cargo cargo +stable-x86_64-pc-windows-gnu build --release
# 产物: target/release/fuck.exe（仅依赖 Windows 系统 DLL）
RUSTUP_HOME=D:/rustup CARGO_HOME=D:/cargo cargo +stable-x86_64-pc-windows-gnu test
python scripts/cross_check.py D:/claude/fuck/target/release/fuck.exe
python scripts/regression_v2.py D:/claude/fuck/target/release/fuck.exe
```
（Rust 工具链放在 `D:/rustup` 是因中文用户名路径会被 MinGW 链接器拒绝；cargo 镜像配在 `D:/cargo/config.toml`。）

## 已知限制（v0.2）

- 内存：整包读入内存、固实流与 entries 各一份——压缩峰值约 45MB + 3×输入，解压约 44MB + 2.2×输入（20MB 实测压 116MB / 解 95MB）。
- 速度：FCM 约 1MB/s；>100MB 大文件用 size 策略会等很久（可先用 `--strategy fast`）。
- 小归档（~100KB 以下）`.fuck` 固定头+索引约 1.4KB，FCM 收益小，可考虑 fast 或 tgz。
- zip 不支持 zip64 / 加密 / 非 store-deflate 方法；tar.gz 仅 ustar 写（读支持 PAX path / GNU 长名）。
- 加密仅 .fuck 密码模式；X25519 公钥模式未做。
- 二进制混合语料只赢 360 .7z 1.3%（缺稀疏/记录/间接模型与 BCJ 预处理）。
- 可移植性（Linux/Android/iOS 迁移前要改）：Windows 本地时区 FFI、路径碰撞检查硬编码 `\`、FCM 34MB 固定表不适合低内存手机、32 位截断点、非 UTF-8 文件名。
- 部分底层错误信息仍为英文（如 `fuck: payload integrity check failed`、`deflate: ...`）。
- v0.1.0 旧格式 `.fuck` 不兼容。

## 变更记录
- v0.2.0：新增自研 FCM 上下文混合 codec（codec id=3），size 策略默认取 LZC/FCM 较小者；新增 `lzc` 策略；修复安全/健壮性问题（见 docs/qa-report-*.md）
- v0.1.0：LZC + `.fuck` v1 容器 + zip/tar/tar.gz + CLI
