# Fuck压缩 (fuck) v0.2.0 — Windows 第一版

Rust 自研压缩引擎 + `.fuck` 原生容器 + zip / tar / tar.gz 兼容读写。

## 自研组件（非套壳）
- **FCM (v2 主力)**：自研 bit-level 上下文混合（order 0/1/2/3/4/6 + word + match model → StateMap → logistic mixer → 2 级 APM → 二进制算术编码，全定点）。`.fuck` 默认 size 策略使用；比 360压缩(.7z -mx5) 小 11~20%，文本类比 xz -9e 小 16~20%，约 1MB/s。
- **LZC**：自研 LZ77（hash-chain 匹配 + lazy）+ 自适应二进制 range coder（11-bit 概率模型，order-1 literal 上下文、rep0 重复距离、长度树、距离位树）。fast / lzc 策略使用。
- **DEFLATE**：自研 RFC1951 编码器（动态/固定 Huffman + stored，Zopfli 式长度受限 Huffman）+ 解码器，用于 zip / tar.gz 兼容。
- **gzip**：自研 RFC1952 封装。
- **CRC32 / SHA-256 / HMAC**：自研。加密用 RustCrypto `chacha20poly1305`（XChaCha20-Poly1305）+ `argon2`（Argon2id），getrandom 随机源。
- **ZIP / tar**：自研容器读写（无第三方 zip/tar crate）。

## `.fuck` v1 格式
```
[198B 头] magic "FUCK" | ver | flags | cipher | kdf(m,t,p) | salt[16] | wrapped_dek[48]
          | nonce_prefix[8] | archive_id[16] | index_codec + lens | payload_codec + lens
          | chunk_size | sha256(前166B)
[index]   索引（lzc/store 压缩；有密码时 XChaCha20-Poly1305 加密，隐藏文件名）
[payload] 固实流（按扩展名排序拼接全部文件）→ LZC/store 压缩 → 分 1MiB 块 AEAD 加密（有密码时）
```
- 密码模式：Argon2id(64MiB, t=3, p=1) → KEK；随机 DEK 被 KEK 包裹存于头部；数据/索引用 DEK 派生子密钥。
- 每块 nonce = prefix(8)+块号(8)+0(8)，AAD 绑定 archive_id + 块号 + 总块数，防截断/重排/篡改。
- 解压校验每文件 CRC32 + SHA-256。

## CLI
```
fuck c <输入...> [-o 输出] [--format fuck|zip|tar|tgz] [-p 密码] [--strategy size|fast|store] [-l 1-9]
fuck x <压缩包> [-C 输出目录] [-p 密码]      # 按魔数自动识别容器
fuck t <压缩包> [-p 密码]
fuck i <压缩包>
```

## 构建（Windows MinGW；本机 MSVC 链接器不可用）
```
RUSTUP_HOME=D:/rustup CARGO_HOME=D:/cargo cargo +stable-x86_64-pc-windows-gnu build --release
# 产物: target/release/fuck.exe
```
交叉验证：`python scripts/cross_check.py target/release/fuck.exe`（与 Python zlib/zipfile/tarfile 互通测试）。

## 已知限制（v0.2）
- zip 不支持 zip64 / 加密 / 非 deflate-store 方法；tar.gz 仅 ustar。
- 加密只支持 .fuck（密码模式）；X25519 公钥模式未做。
- 固实流整块进内存；LIC 窗口 64MiB；文件 >4GB 未测。
- FCM（上下文混合）等 v2 算法尚未加入。

## v0.2 变更
- 新增自研 FCM 上下文混合 codec（codec id=3），`--strategy size` 默认使用；实测见 `docs/v2-fcm-benchmark.md`
- 新策略 `lzc`（LZC + `-l 1-9`）
