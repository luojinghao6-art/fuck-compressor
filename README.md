# Fuck压缩 (fuck) v0.4.0 — Windows / Linux / Android / iOS 版

Rust 自研压缩引擎 + `.fuck` 原生容器 + zip / tar / tar.gz 兼容读写。

## 安装与使用（最终用户）

**Windows（x64，Windows 10/11）**
1. 双击 `Fuck压缩-Setup-0.4.0.exe` → UAC 选「是」（管理员装到 `C:\Program Files\Fuck压缩`；取消提权则按当前用户装到用户程序目录）。可选勾选「创建桌面快捷方式」「把 .fuck 归档关联到 Fuck压缩」（默认勾选）；开始菜单建「Fuck压缩」「Fuck压缩 命令行」「卸载 Fuck压缩」。
2. 启动：桌面/开始菜单「Fuck压缩」；「Fuck压缩 命令行」打开命令行窗口并停住（`fuck.exe` 在安装目录里，没有加 PATH）。双击 `.fuck` 文件会用 GUI 打开。
3. 卸载：设置 → 应用 → Fuck压缩 → 卸载（或开始菜单「卸载 Fuck压缩」），会清掉快捷方式和 `.fuck` 关联。
4. 静默安装（脚本/批量）：`Fuck压缩-Setup-0.4.0.exe /VERYSILENT /CURRENTUSER /DIR="D:\Apps\Fuck"`，`/TASKS=""` 表示不建快捷方式也不建关联。
5. 安装包没有代码签名，SmartScreen 可能提示“Windows 已保护你的电脑”→ 更多信息 → 仍要运行。

**Linux（x86_64，glibc ≥ 2.35，如 Ubuntu 22.04+/Debian 12+/Fedora 35+）**
1. `.deb`：`sudo apt install ./fuck-compressor_0.4.0_amd64.deb`（或 `sudo dpkg -i fuck-compressor_0.4.0_amd64.deb`）。装完应用菜单出现「Fuck压缩」；命令行有 `fuck`（CLI）、`fuck-gui`（GUI）、`fuck-static`（零依赖静态 CLI）；`.fuck` 关联到 GUI。
2. 便携包：`tar xzf fuck-compressor-0.4.0-linux-x86_64.tar.gz && cd fuck-compressor-0.4.0-linux-x86_64 && ./install.sh --user`（装到 `~/.local`）或 `sudo ./install.sh`（装到 `/usr/local`）。
3. 卸载：`sudo apt remove fuck-compressor`；便携包没有卸载脚本，删掉对应前缀下的 `bin/{fuck,fuck-gui,fuck-static}` 与 `share/{applications/fuck-gui.desktop, mime/packages/fuck-compressor.xml, icons/hicolor/*/apps/fuck.png, pixmaps/fuck.png}` 即可。
4. 中文界面需要系统有 CJK 字体（建议 `fonts-wqy-microhei` 或 `fonts-noto-cjk`）；文件对话框需要桌面自带的 `xdg-desktop-portal`。

## 自研组件（非套壳）

- **FCM（主力，默认 size 策略）**：自研 bit-level 上下文混合 codec（`crates/fuck-core/src/fcm.rs`，全定点整数、跨平台逐位一致）。
  - 字节边界上下文（12 路）：order 0/1/2/3/4/6/8 哈希上下文 + word 模型 + 4 个稀疏上下文（(-2,-4)、(-1,-3)、(-1,-4)、(-2,-3,-5)）+ match 模型（8 字节哈希、4 字节回验、长度桶）
  - 每 bit：256 状态非平稳 bit-history 表 → 每模型独立 StateMap（22-bit 概率+计数）→ stretch → logistic mixer（32 组：bitpos × match 状态）→ 2 级 APM/SSE → 12-bit 二进制算术编码
  - 内存：每实例约 50 MB 固定表（46 MB 上下文/匹配表 + 约 4.3 MB APM2）+ 历史缓冲（=输入大小）；单线程速度约 0.15–0.5 MB/s（大表随机访问受缓存/电源状态影响大）
- **FCM-Lite（`fcm_lite.rs`，codec id=5，`balanced` 策略 / GUI 默认「均衡」）**：同一套 bit-history→StateMap→mixer→2 级 APM→算术编码，但 6 个哈希上下文（order 1/2/3/4/6/word）+ order0 直表 + match，上下文表改为 **16 字节哈希桶（1 校验字节 + 15 个 nibble 树状态）**，每 nibble 每上下文只随机访问一次（不再每 bit 一次），表缩小到 ~8 MB（6 个上下文表 5.6MB + match 2MB + APM2 0.5MB）。实测比 FCM **快 2.5–3×**（压缩与解压同速），体积约大 **1%（8MB 源码 9.41%→9.51%）到 5–7%（小文件/二进制）**。
- **BCJ 预处理**：自研可逆 x86/x64 near-call/jmp 地址归一化滤波器（`bcj.rs`），对 PE/ELF x86 可执行文件按文件自动启用，记录在索引条目的 filter 字段；实测 3 个 System32 exe 省 0.4–3.6%。
- **LZC**：自研 LZ77（hash-chain + lazy）+ 自适应二进制 range coder。`fast` / `lzc` 策略使用。
- **DEFLATE**：自研 RFC1951 编码器（动态/固定 Huffman + stored，package-merge 长度受限 Huffman）+ 解码器，用于 zip / tar.gz 兼容。
- **gzip / CRC32**：自研。加密/哈希/校验用 RustCrypto `chacha20poly1305` + `argon2` + `sha2`（自动走 CPU SHA-NI）+ `crc32fast`（PCLMULQDQ）+ `getrandom` + `zeroize`（仅 6 个直接依赖，全部 MIT/Apache/BSD）。
- **ZIP / tar**：自研容器读写（读支持 PAX path / GNU LongLink / Info-ZIP 0x7075 Unicode 文件名）。

## `.fuck` 格式（v0.4：version=3，头 286 字节，分段 payload）

```
[286B 头] magic "FUCK" | ver=3 | flags | cipher | kdf(m,t,p) | salt[16] | wrap_nonce[24]
          | wrapped_dek[48] | nonce_prefix[8] | archive_id[16]
          | index_codec + index_comp_len + index_raw_len + index_stored_len + index_comp_sha[32]
          | payload_codec + payload_comp_len + payload_raw_len + payload_stored_len + payload_comp_sha[32]
          | chunk_size | sha256(前 254B)
[index]   索引（lzc/store 压缩；条目含 filter 字节；有密码时 XChaCha20-Poly1305 加密，隐藏文件名）
[payload] 固实流（按扩展名排序拼接全部文件；x86 x64 PE/ELF 先过 BCJ；.NET IL-only 跳过）
          → 按文件边界分段（不可压文件单独成 store 段；可压段 min(FCM, LZC-9)，size 策略下再切成 4 MiB 子块）
          → 段表 [u32 n][codec,raw_len,comp_len]*n 置于压缩数据前 → 分 1MiB 块 AEAD 加密（有密码时）
```

- codec id：0=store，1=lzc，2=deflate，3=fcm，4=mixed（payload 分段），5=fcm-lite（均衡快档）；filter：0=none，1=x86 BCJ。
- 密码模式：Argon2id(64MiB, t=3, p=1) → KEK；随机 DEK 被 KEK 包裹（随机 24B wrap nonce）；索引/载荷各用 DEK 的 HMAC 派生子密钥。
- 每块 nonce = prefix(8)+块号(8)+0(8)；AAD = sha256(头 body) || kind || 块号 || 总块数；未加密头内未用字段须为规范 0。
- 解压校验：头 sha256、AEAD tag、索引/载荷压缩数据 sha256、每文件 CRC32 + SHA-256（对解 filter 后的原始数据）。
- 防 DoS：KDF 参数上限（m ≤ 256MiB、t ≤ 16、p ≤ 8）；分段解压预算**全局只计一次基数**：store 原长 + lzc 压缩×4096 + fcm 压缩×128 + 68MiB，总 raw 上限 4GiB、FCM 段 raw 合计 ≤1GiB，段 codec 仅 store/lzc/fcm；索引预算 comp×64+4MiB 且 ≤512MiB；zip/gzip 解压 comp×512+32MiB；LZC/FCM 截断流及时报错；路径穿越/大小写冲突写盘前全量校验。
- **并行**：压缩时把可压段切成 4 MiB 子块、最多 12 个线程并行（`std::thread::scope`，进度经原子计数汇总回调）；整包解压/解包时各段并行解码（最多 8 线程）。预览对文本/hex 只解前 256 KiB 前缀（图片全量；非图片扩展名前缀命中图片魔数时自动补读全量并缓存前缀），“用默认程序打开”/另存为走 `read_entry_fast` 并行单条目读取（最多 8 线程，各段只解到所需字节）。
- **不兼容旧存档**：v0.1.0（198 字节头）、v0.2.x（version=1）、v0.3.x（version=2）都会给出明确提示“旧格式存档不兼容，请重压”。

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
  --strategy <s>          size（默认，取 LZC-9 与 FCM 中较小者，通常为 FCM；体积最小）
                          | balanced（FCM-Lite：快 2.5-3 倍，体积大 1-7%）| fast（LZC 级别 3）
                          | lzc（LZC，可配 -l，默认 9）| store（不压）
  -l, --level <1-9>       只对 fast/lzc 策略与 zip/tgz 的 deflate 有效（size/store 忽略）
  以 '-' 开头的文件名用 ./-name 或放在 -- 之后
```

## 基准（3MB 语料，`.fuck` 输出含头/索引；v0.4.0 实测）

| 语料 | v1 LZC | v2 FCM | **v0.4 FCM** | 360 .7z (≈7z -mx5) | 360 .zip | xz -9e | v0.4/360.7z | v0.4/xz |
|---|---:|---:|---:|---:|---:|---:|---:|---:|
| A 源码混合 3,011,416B | 592,383 | 440,771 | **436,592** | 531,199 | 713,234 | 522,500 | 82.2% | 83.6% |
| B 英文文本 3,001,976B | 793,994 | 566,967 | **564,178** | 705,387 | 828,343 | 701,028 | 80.0% | 80.5% |
| C 二进制混合 2,999,328B | 1,241,384 | 1,099,926 | **1,052,652** | 1,114,090 | 1,274,762 | 1,110,024 | 94.5% | 94.8% |
| D1 中文 UTF-8 3,128,146B | 985,816 | 723,275 | **717,490** | 857,743 | 1,099,027 | 855,512 | 83.65% | 83.9% |
| D2 中文 GBK 2,421,730B | 919,568 | 735,798 | **729,425** | 828,689 | 1,037,429 | 827,492 | 88.0% | 88.1% |

- 二进制：C 语料（300KB 随机+3 个 System32 exe+680KB 低熵记录）比 v2 小 4.3%。若是真实目录（exe 为独立文件走 BCJ + 随机文件走 store 段）：v0.4 `.fuck` **1,019,220 B** vs 360 .7z 1,087,916 B = **93.7%**（省 6.3%）；分段明细：记录文件 FCM 17KB、随机文件 store 300KB、3 个 exe FCM 701KB。
- 文本/源码：比 360压缩（7z -mx5 内核）小 12–20%，比 xz -9e 小 12–20%；二进制为 xz 的 94.8%。
- 详细数据与说明：`docs/v2-fcm-benchmark.md`、`docs/v3-binary-benchmark.md`、`docs/qa-report-round2-2026-12-18.md`。

## Android 端（`D:\claude\fuck-android`，2026-12-19）
`crates/fuck-android`（JNI cdylib，链接 fuck-core，arm64-v8a + x86_64，已按 16 KB 页对齐）+ `D:\claude\fuck-android` 原生 Kotlin App（纯 android.* 控件、无 AndroidX，minSdk 26 / targetSdk 36，自签名 keystore 不入库，Release APK 约 1.64 MB；手机安装方法见 `D:\claude\fuck-android\README.md`「在手机上安装」）：「压缩」页（SAF 选文件/文件夹 → 缓存 → 引擎 → 存到所选位置；`.fuck`/`.zip`/`.tar.gz`、均衡/极限/快/不压缩、密码、进度百分比 + 速度/ETA）；「浏览 · 解压」页（打开 .fuck/.zip/.tar/.tar.gz、加密包错/对密码；包内文件夹逐级浏览 + 搜索 + 排序；文本 UTF-8/UTF-16 BOM/GBK + 图片 + 十六进制预览；长按另存单文件；测试归档校验哈希；解压全部到 SAF 文件夹带百分比进度与取消；最近打开列表；⋮ 菜单压缩报告/关于/帮助）。构建：`bash scripts/build-android.sh`（NDK r27c + JDK17 + Gradle 9.8.1）→ `D:\claude\fuck-android\dist\Fuck压缩-Android-v0.4.0.apk`。Android 15 x86_64 模拟器全流程实测（与本机 CLI 交叉校验哈希一致）。详见 `D:\claude\fuck-android\README.md`。

## iOS 端（`D:\claude\fuck-ios`，2026-12-19；源码独立仓库 <https://github.com/luojinghao6-art/fuck-ios>）
`crates/fuck-ios`（C ABI staticlib `libfuck_core_ios.a`，链接 fuck-core，arm64）+ `D:\claude\fuck-ios` 纯 Objective-C App（UIKit 纯代码、无 Storyboard/Swift/第三方库，min iOS 15.0，仅 iPhone 竖屏，bundle `com.fuck.compressor`）。Windows 上无 Mac 打包：Zig 交叉编译 → SDK tbd 生成 stub dylib → 链接（`patch_ar.py` 把 Rust 静态库成员的 iOS 平台命令改成 macOS 过 Zig 链接器，最后改回 iOS）→ 打 ipa → `verify_ipa.py` 自检；一键 `scripts/build-ios.sh`。**ipa 不签名**，用 Sideloadly/AltStore 重签安装（免费账号 7 天）。功能与 Android v0.4.0 对齐：压缩页（多选文件/文件夹先复制进缓存、格式三 chips、方式四 chips、密码仅 .fuck、进度+速度+ETA、导出框保存、压缩报告）；浏览页（自动嗅探打开、加密包密码重试、最近打开 NSUserDefaults 书签、包内文件夹逐级浏览 + `..（上一级）`、搜索、排序、文本/图片(ImageIO ≤2048 缩略图 >16 MP 降级十六进制)/十六进制预览、长按另存单条目 ≤64MB（进度+取消）、测试归档按格式校验（.fuck CRC32+SHA-256 / zip CRC32 / tar.gz gzip CRC32 / tar 仅结构）进度+取消、解压全部到所选文件夹 进度+取消、错误中文映射）。产物 `D:\claude\fuck-ios\dist\FuckCompressor.ipa`（build 4，554,197 B，exe 1.16 MB，deps 全为 `/System/Library` 与 `/usr/lib`）。**只做了静态核对 + host 上 Rust C ABI 测试，未真机实跑**；细节、工具链两处修复（autostub 符号判定/`objc-eh-types`）与限制见 `docs/ios.md`。

## 图标与安装包（2026-12-19）
统一图标取自手绘原图 `assets/icon-src.jpg`（`scripts/make_icon.py` → `assets/icon/fuck_{16..1024}.png` + `fuck.ico`，暖白圆角底板 + 墨迹；ICO 16–128 用 BMP 帧、256 用 PNG 帧）：已嵌入 `fuck-gui.exe`/`fuck.exe`（图标 + 版本资源，`build.rs` + `winresource`）、GUI 窗口图标（两平台，`with_icon` + `with_app_id("fuck-gui")`）、Linux .desktop/hicolor 图标。安装包：Windows `dist-win\Fuck压缩-Setup-0.4.0.exe`（Inno Setup 7，`installer/windows/fuck.iss`；快捷方式 + `.fuck` 关联 + 卸载）；Linux `dist-linux/fuck-compressor_0.4.0_amd64.deb` 与 `fuck-compressor-0.4.0-linux-x86_64.tar.gz`（`scripts/build-linux-deb.sh`；desktop 条目 + `application/x-fuck-archive` MIME + hicolor 图标 + install.sh）。构建/验收细节见 `docs/packaging.md`。

## Linux 端（`dist-linux/`，2026-12-19）
同一套源码迁出 CLI + GUI：`fuck`（CLI，glibc≥2.34）、`fuck-gui`（eframe glow，X11+Wayland 运行时 dlopen，glibc≥2.35）、`fuck-static`（musl 全静态 CLI，零依赖；静态 musl 的 GUI 无法 dlopen X11 故不发）。运行时依赖、迁移改动、验证记录见 `docs/linux.md`；WSL 一键构建脚本 `scripts/build-linux-wsl.sh`（Ubuntu 24.04，产物拷回 `dist-linux/` + `SHA256SUMS.txt`，该目录 gitignore）。已在 WSL Ubuntu 24.04 上跑通 core 测试 35+13、CLI 全格式/加密/中文文件名、GUI 在 Xvfb+llvmpipe 下的自动驱动（打开/预览/截图/压缩对话框/加密包/open-default 提取）。

## 构建（Windows MinGW；本机 MSVC 链接器不可用）

```
RUSTUP_HOME=D:/rustup CARGO_HOME=D:/cargo cargo +stable-x86_64-pc-windows-gnu build --release
# 产物: target/release/fuck.exe（仅依赖 Windows 系统 DLL）
RUSTUP_HOME=D:/rustup CARGO_HOME=D:/cargo cargo +stable-x86_64-pc-windows-gnu test
python scripts/cross_check.py D:/claude/fuck/target/release/fuck.exe
python scripts/regression_v2.py D:/claude/fuck/target/release/fuck.exe
```

## FCM vs FCM-Lite 实测（本机 i7-13650HX，电池省电模式下数值会整体变慢，括号为相对倍率）

| 样本 | FCM 体积 / 耗时 | FCM-Lite 体积 / 耗时 | 体积变化 | 速度 |
|---|---|---|---|---|
| 8 MB 源码（2×4MiB 并行） | 789,185 B (9.41%) / 压 5.37s，解 5.21s | 797,453 B (9.51%) / 压 1.94s，解 1.97s | +1.05% | 2.7× |
| 355 KB 源码（单线程） | 58,281 B (16.39%) / 526ms | 61,069 B (17.18%) / 175ms | +4.8% | 3.0× |
| 710 KB PE exe（单线程） | 279,659 B (37.13%) / 1293ms | 298,887 B (39.68%) / 409ms | +6.9% | 3.2× |

其它提速：payload 加密块并行解密（1MiB 块各自 nonce/AAD，最多 8 线程原地写入预分配缓冲）；CRC32 换 `crc32fast`（硬件加速）；整包解压各段并行（FCM/FCM-Lite/LZC/store 段互不依赖）。详细见 `docs/fcm-lite-benchmark.md`。

## 已知限制（v0.4）

- 内存：整包读入内存；分段后单段 ≤16MiB。20MB 文本分 16+4MiB 两段实测：压缩峰值 ~116MB、解压 ~90MB；fast/lzc 解压峰值约 40MB；store 大文件峰值约 5×输入（多份拷贝）。绝对解压上限 4GiB（>4GiB 的单归档不支持）。
- 速度：FCM 单线程约 0.15–0.5 MB/s（随电源模式波动极大，电池"办公"计划可能比插电慢数倍）；FCM-Lite 约快 2.5–3×。FCM 段内部是串行算术编码，无法再并行（新包可压段切成 4 MiB 子块，单段最深 ~4 MiB；旧 16 MiB 布局包深处文件首次预览较慢）。
- BCJ 只对 x86/x64 PE/ELF 文件生效（ARM64、RISC-V 未做）；对无法归类为 exe 的裸二进制流不生效。
- 小归档：`.fuck` 固定头 286B + 索引约 80B/条目（单文件约 360–400B），条目多时索引随之增长；~100KB 以下 FCM 收益有限。
- 分段按文件边界（顺序为按扩展名排序后的固实流）：一个文件内部若前半随机后半文本仍是同一段；不可压数据是独立文件时才单独 store。
- 单文件 >16MiB 会被切成 16MiB 段，段间上下文丢失使 fast/lzc 输出回退约 4%（FCM 约 -1%）；交替小文件段间上下文丢失，20 段 FCM 文本比单段大 ~30%。
- BCJ 对所有原生 x86/x64 PE/ELF 生效，跳过 .NET IL-only 程序集；对个别 DLL 仍有 ±1% 的小幅负收益。
- zip 不支持 zip64 / 加密 / 非 store-deflate 方法；tar/tar.gz 写端 ustar，路径放不下时（单段 >100 字节或总长 >255 字节）自动改用 GNU LongLink (`././@LongLink`)，读端支持 ustar / PAX path / GNU 长名。
- 加密仅 .fuck 密码模式；X25519 公钥模式未做。
- 可移植性：Windows / Linux x86_64 / Android（arm64-v8a、x86_64）/ iOS arm64 已迁；剩余是 ARM64 桌面与 32 位（FCM 固定 46MB 表不适合低内存设备、非 UTF-8 文件名）。iOS 端只做了静态核对与 host C ABI 测试，未真机实跑。解压路径校验从 Android 轮起按平台区分：Windows 保留保留设备名/大小写冲突/`:`/尾部点空格限制，POSIX（Linux/Android）只拦绝对路径与 `..`。
- 部分底层错误信息仍为英文。
- v0.1.0 / v0.2.x 旧 `.fuck` 存档均不兼容。

## 变更记录
- v0.4.0（iOS build 4，2026-12-20）：第 8 轮 QA（20 agent）修复 —— `CFBundleDocumentTypes` 补 `CFBundleTypeRole`（选择器全灰根因候选）；FKCrash 追加写 + sigaltstack + ucontext + Rust panic hook；所有弹窗走 `presentModal`（不再卡死 busy）；zip/tar 按需读盘与前缀预览、`.fuck` 缓存上限、线程上限与 iOS 预算、空间/体积预检；APFS 大小写碰撞校验；`fuck_preview_cb` 进度取消；错误中文化补全与 kdf 误判修复；键盘/浅色外观/Dynamic Type/安全区；图标 alpha 合成；`-target aarch64-ios.15.0` + sdk=16.5。清单 `docs/round8-ios-fixes-2026-12-20.md`。ipa 554,197 B sha256 `2ac97bb2…`，未真机。
- v0.4.0（iOS build 3，2026-12-19）：build 2 真机「点击就闪退」→ 添加文件/文件夹选择器回退为 `asCopy:NO`（open-in-place，靠 build 2 的 Info.plist 声明放行），选择器 delegate 与选后处理包 `@try/@catch`；新增 `src/FKCrash.h/.m` 崩溃日志（NSException + SIGABRT/SEGV/BUS/ILL/FPE/TRAP → `<Documents>/fk_last_crash.txt`，下次启动弹窗显示）；`CFBundleVersion` 3。ipa 502,115 B sha256 `bceeca15…`。
- v0.4.0（iOS build 2，2026-12-19）：真机反馈文件/文件夹选择器条目全灰不可选 → 根因是 open-in-place 模式缺 `LSSupportsOpeningDocumentsInPlace` 与 `CFBundleDocumentTypes` 声明；新增 `D:\claude\fuck-ios\Info.plist`（in-place 开关、文件共享、声明 `public.item`/`public.folder`/… 及导出 `com.fuck.archive`），压缩页「添加文件/文件夹」改用 `asCopy:YES` 导入模式；`CFBundleVersion` 2。ipa 499,042 B sha256 `8f18ca0a…9bd2`。
- v0.4.0（iOS 端首发，2026-12-19）：新增 `crates/fuck-ios`（C ABI staticlib：version/open/close/preview/compress/cancel_extract/extract，含 host 测试）与 `D:\claude\fuck-ios` ObjC App（压缩页 + 浏览·解压页，功能对齐 Android v0.4.0；文档选择器导入/导出/选目标文件夹、ImageIO 安全解码、书签最近打开）。构建 `scripts/build-ios.sh` + `tools/patch_ar.py`；修了共享工具 `ios-ipa/tools/autostub.py` 两处（`.o` 里 `n_value==0` 的已定义符号被当未定义 → 29 个 Rust 符号 missing；tbd v4 的 `objc-eh-types`/`weak-def-symbols` 未解析 → `_OBJC_EHTYPE_$_NSException` undefined）。产物 `FuckCompressor.ipa` 约 0.50 MB、`verify_ipa.py` RESULT: OK、autostub missing 0；未签名、未真机测试，详见 `docs/ios.md`。
- v0.4.0（Android 功能补齐，2026-12-19）：core 新增 `extract_cb`（并行解段 + 逐条校验写入，进度按字节、原子取消；.fuck/.zip/.tar/.tar.gz）并加 `extract_cb_progress_and_cancel` 测试；JNI 加 `nativeExtractProgress`/`nativeCancelExtract`。App 补齐：**包内文件夹逐级浏览**（面包屑信息栏、`..（上一级）`、返回键逐级回退）、**搜索**（名称/路径）、**排序**（名称/大小/类型）、**测试归档**（CRC32+SHA-256，带百分比进度可取消）、**解压进度 + 取消**（解码阶段 Rust 原子标志，写 SAF 阶段 Kotlin 检查）、**压缩速度/ETA**、**⋮ 菜单**（压缩报告 / 关于 / 使用帮助）、**单条目另存**（长按文件或预览对话框，≤64 MB）、**最近打开**（SharedPreferences + SAF 持久授权）、**自适应图标**（anydpi-v26 + 手绘墨迹前景）、**常见错误中文映射**（friendlyError）；列表改 ViewHolder 复用、目录行显示父路径/去重大小列、十六进制预览横向滚动并标注截断、空归档解压文案。模拟器全部实测通过。APK 约 1.64 MB。
- v0.4.0（Android 第 7 轮 QA + core 修复，2026-12-19）：**core**：修加密 payload >8MiB（>8 个 1MiB 块、每线程多块）解密时 `payload length overflow`（`decrypt_range` 明文偏移独立累计，之前第 5 轮的修法在 chunks_per>1 时仍错；影响 CLI/GUI/Android，新增 9.5MB 加密往返回归测试）；`sanitize_path`/`validate_extract_paths` 的 Windows 规则按平台 gate（POSIX 允许 `a:b`、`aux.txt`、`A.txt`+`a.txt`）。**Android**：`.so` 加 `-Wl,-z,max-page-size=16384`（16KB 页设备）；targetSdk 36；keystore/口令移出仓库（`keystore.properties` gitignore）、`dist/` 与 `_qa/` 忽略、wrapper 加 sha256；API 35 状态栏改 edge-to-edge insets（蓝条垫到状态栏后）、导航栏深色图标；密码框掩码修复；`ui{}` 销毁后不弹窗、图片预览后台降采样+40M 像素上限防 OOM、`onDestroy` 后台关 session、失败清空旧归档状态、`catch Throwable` 防 busy 卡死、`cache/arc` 只留当前包、回调异常清除；UTF-16 BOM 按文本预览、截断提示【仅显示前 X / 共 Y】修好显示、保存默认 Download、`.tar.gz` 默认后缀、压大显示「增大 X%」、密码框切格式保留并提示限制、busy 置灰+清空拦截、取消文案；README 补手机安装说明与签名节。详见 `docs/qa-report-round7-android-2026-12-19.md`。
- v0.4.0（Android 端，2026-12-19）：新增 `crates/fuck-android`（JNI：nativeOpen/nativePreview/nativeCompress(带进度回调)/nativeExtract/nativeClose/nativeVersion）与 `D:\claude\fuck-android` Kotlin App（压缩 / 浏览预览 / 解压全部，SAF，无 AndroidX，arm64-v8a+x86_64）；`scripts/build-android.sh` 一键构建；APK 图标复用统一手绘图。Android 15 x86_64 模拟器实测：压缩（文本/文件夹/加密/中文名/zip/tgz）、加密包密码重试、文本/图片/hex 预览、解压到 SAF 文件夹均通过，产物经宿主 CLI/python 校验哈希一致。
- v0.4.0（第 6 轮 QA 修复，2026-12-19）：修 20 agent 报的问题：`.deb` 依赖改 `libc6 (>= 2.35)`（fuck-gui 强引用 `hypotf@GLIBC_2.35`）；tar.gz 的 `install.sh` 改纯 shell 生成 desktop（不再 sed，含 `& # 空格` 的 HOME 安全）、安装 MIME xml 并刷新缓存、未知参数报错退出；deb 加 `copyright`/`changelog.Debian.gz`/`md5sums`、Maintainer 换有效邮箱、`umask 022`、`SOURCE_DATE_EPOCH` + tar `--sort/--mtime/--owner=0` 可复现、Recommends/Depends 重整；`build-linux-wsl.sh` 重跑不再把 SHA256SUMS 覆写成 3 项、排除 `dist-win/`；`fuck.ico` 16–128 改 BMP DIB 帧（256 仍 PNG，修 .NET `System.Drawing.Icon` 读崩）、母版直接缩、圆角抗锯齿、空图保护；Wayland 设 `with_app_id("fuck-gui")`；`fuck-gui --version/--help` 不再开窗；坏 `.fuck` 命令行参数报“打不开”而不是弹压缩框；`xdg-open`/`rundll32`/`explorer` 启动失败如实报错、Linux 不谎称「打开方式对话框」；tar 写出补 GNU LongLink（>100B 文件名/>255B 路径不再报 path too long）；`localtime_r` time_t 按指针宽度；`build.rs` 改查 `CARGO_CFG_TARGET_OS`（交叉编译也正确）；Inno：`VersionInfoVersion=0.4.0.0`、`ChangesAssociations=yes`、`.fuck` 空键清理、命令行快捷方式改 `cmd /k`；README 补最终用户安装/启动/卸载说明，`docs/linux.md` 过时句清理。详见 `docs/qa-report-round6-2026-12-19.md`。
- v0.4.0（图标 + 安装包，2026-12-19）：统一手绘图标（`scripts/make_icon.py` → `assets/icon/`）；Windows exe 嵌入图标与版本资源（`build.rs` + `winresource`，GUI/CLI 都做）；GUI 窗口图标 `with_icon`；Inno Setup 7 安装包（`installer/windows/fuck.iss` → `dist-win/Fuck压缩-Setup-0.4.0.exe`，快捷方式、`.fuck` 关联按用户/管理员双写、卸载）；Linux `.deb` + 便携 tar.gz（`installer/linux/*`、`scripts/build-linux-deb.sh`：desktop 条目、MIME、hicolor/pixmaps 图标、postinst 缓存刷新、install.sh）。详见 `docs/packaging.md`。
- v0.4.0（Linux 端，2026-12-19）：代码迁移到 Linux（CLI + GUI）：eframe 启用 `x11`/`wayland` feature；core `zip.rs` 本地时区 unix 实现（`localtime_r`）；GUI `xdg-open` 打开文件/文件夹、`打开方式…` 降级为默认程序、Linux CJK 字体候选（Noto CJK / wqy-microhei / wqy-zenhei / DroidSansFallback / uming）、`normalize_path` POSIX 大小写敏感；`windows_subsystem` 属性加 `target_os="windows"` 条件。产物在 `dist-linux/`（见 `docs/linux.md`）。
- v0.4.0（第 5 轮 QA 修复，2026-12-19）：修加密包 payload >1 MiB 时并行解密密文偏移错误（漏算每块 16B AEAD tag，3c50424 引入，CLI/GUI 全部路径报 decrypt failed）；4 字节 `FUCK` 头 panic；最小化窗口截图崩溃（改记 `SHOT_ERR`）；改名/无扩展名大图预览被 256 KiB 前缀截断报错（改为补读全量）；`looks_like_image` 收紧 BMP 魔数；深段条目进度停在 0%（按比例折算）；切到目录/TooBig 取消旧预览；打开/另存为前先取消预览避免双重并行解码；并行读取校验 FCM 流头 `raw_len`、限制未信任内存预留、出错即停其余 worker、不再上报假 100%；GBK 截断修补；`.ico` 归为二进制；Note 秒数按 codec 加权；自动驱动 busy 返回 `ERR busy`。测试 35 + 13 全过；详见 `docs/qa-report-round5-2026-12-19.md`。
- v0.4.0（GUI 大文件预览/打开修复，2026-12-19）：进度改为整条目单调（不再按 4 MiB 段重置）；文本/hex 预览只解码前 256 KiB 前缀、图片大跨段走并行；新增并行单条目读取 `read_entry_fast`（46 MiB 条目 ~115s → ~29s）。详见 `docs/gui.md`。
- v0.4.0（性能）：新增 FCM-Lite（codec 5，balanced 策略，GUI 默认均衡档）；并行解密；CRC32 硬件加速；FCM 热路径优化（常量表/扁平 StateMap/倒数表）。
- v0.4.0：payload 分段（version=3，payload_codec=4 mixed）：按文件边界识别不可压文件单独 store 段，可压段各自选 min(FCM, LZC-9)；二进制目录 95.7%→93.7%（比 v0.3 省 2.1%）；旧 version=2 存档明确提示不兼容；mixed_incompressible_segments 回归测试。
- v0.3.0：FCM 加 order-8 + 4 个稀疏上下文（二进制 -4.3%，文本 -0.5~1%）；新增自研 x86 BCJ 预处理（按文件自动检测，索引入 filter 字段，格式 version=2）；旧版存档明确报错。
- v0.2.0：新增自研 FCM；size 取 LZC/FCM 较小者；新增 lzc 策略。
- v0.1.0：LZC + `.fuck` v1 容器 + zip/tar/tar.gz + CLI。

## v0.4.0 第四轮 QA
见 `docs/qa-report-round4-2026-12-18.md`（15 agent：分段往返全过、独立解析器验证、Dbin 93.7%、12MB 混合目录 94.97%；修复全局解压预算、LZC 截断、FCM 空段、zip EOCD/本地头校验、i/t 只读头/索引）。

## v0.3.0 第三轮 QA
见 `docs/qa-report-round3-2026-12-18.md`（15 agent：BCJ 正确性、FCM 往返 464 组、fuzz 1917 次调用 0 异常、基准逐字节复现、二进制目录赢 360 .7z 4.5%）。

## Windows GUI（`fuck-gui.exe`）
模板 B「经典工具栏」实现：菜单 + 工具栏 + 文件表 + 状态栏；支持拖拽压缩、打开 .fuck/zip/tar/tar.gz、密码、解压、测试、压缩报告。详见 `docs/gui.md`，构建 `cargo +stable-x86_64-pc-windows-gnu build --release -p fuck-gui`，产物 `target/release/fuck-gui.exe`。
设计稿：`design/gui-templates.html`（A–E 五套模板）。

## 许可

本项目采用 **[PolyForm Noncommercial License 1.0.0](LICENSE)**（非商业使用许可，全文见 `LICENSE`）：

- **允许**：个人学习、研究、实验、业余项目、教学、慈善/教育/公共研究/政府机构等任何非商业目的的使用、修改与分发。
- **禁止**：任何商业用途（包括但不限于商业产品集成、付费分发、商业服务、企业内部商业运营等）。商业授权需另行联系作者（GitHub: [@luojinghao6-art](https://github.com/luojinghao6-art)）。
- 分发时须附带本许可文本及版权声明；按现状提供，不附带任何担保。
- 注意：这不是 OSI 意义上的开源许可证，而是「源码可用、禁止商用」的许可。
