# Fuck压缩 · Android 版

与 Windows / Linux 版同一套压缩引擎（`../crates/fuck-core`），通过 `crates\fuck-android`（JNI cdylib）接入。
纯 `android.*` 控件 + Kotlin（无 AndroidX/Compose 依赖），Release APK 约 **1.6 MB**，带 arm64-v8a + x86_64 两个 ABI。

## 产物

- `dist/Fuck压缩-Android-v0.4.0.apk`（本目录 `dist/` 被 gitignore；versionCode 1 / versionName 0.4.0，`com.fuck.compressor`，minSdk 26（Android 8.0）/ targetSdk 36，约 1.6 MB）
- 签名：`keystore/fuck.jks`（alias `fuck`）+ 本机 `keystore.properties`（storeFile/storePassword/keyAlias/keyPassword）——**两者都不入库**（gitignore，见「签名」）。**keystore 别丢，丢了不能覆盖升级**
- 原生库 `libfuck_core.so` 已按 **16 KB 页**对齐（`-Wl,-z,max-page-size=16384`，LOAD 段 align `0x4000`），Android 15+ 16KB 页设备可加载
- 图标：与桌面端同一张手绘图（`../assets/icon/fuck_*.png` 缩成 mipmap 48–192），头部栏也用它（`nativeVersion()` 来自 Rust）

## 在手机上安装（最终用户）

1. 要求 **Android 8.0 及以上、64 位**（arm64-v8a 主流手机；模拟器/少数设备走 x86_64）。只支持 64 位（无 armv7/32 位 .so），没有命令行工具（CLI 只在 Windows/Linux 桌面版提供）。
2. 把 `Fuck压缩-Android-v0.4.0.apk` 传到手机，用文件管理器点开；系统提示「不允许安装未知应用」时进设置里给对应文件管理器/浏览器开「安装未知应用」权限再返回继续（各厂商文案略不同，小米/华为/OPPO/vivo 一般还要点「继续安装/仍要安装」）。
3. 装上后桌面出现手绘「压」字图标的「Fuck压缩」。App **不申请任何权限**（无网络、无存储权限——文件全部通过系统文件选择器 SAF 授权访问）。
4. 卸载：长按图标卸载，或 设置 → 应用 → Fuck压缩 → 卸载。
5. 本 APK 是自签名（不是应用商店签名），从别的渠道下载的同名包签名不同无法覆盖安装。

## 功能（v0.4.0 + 功能补齐）

**顶栏**：图标 + 「Fuck压缩」 + 版本号（`nativeVersion()` 来自 Rust）+ `⋮` 菜单（**压缩报告**：最近一次压缩的 输出文件/压缩方式/文件数/原始大小/压缩后/压缩率/编码/加密/用时；**关于**：图标+版本+引擎/容器/加密/License+不联网不申请权限；**使用帮助**）。

**压缩页**
- 添加文件（SAF 多选 `ACTION_OPEN_DOCUMENT`）/ 添加文件夹（`ACTION_OPEN_DOCUMENT_TREE`，递归复制子目录）/ 清空；列表显示已选名称。
- 格式：`.fuck 自研` / `.zip` / `.tar.gz`；方式：`均衡·推荐`（FCM-Lite）/ `极限`（FCM）/ `快一点`（LZC）/ `不压缩`（store）；密码（可选，仅 .fuck，XChaCha20-Poly1305 + Argon2id；密码框有掩码；切到 .zip/.tar.gz 时密码框禁用并保留已输入内容，点「开始压缩」会提示「密码只支持 .fuck 格式…」）。
- 开始压缩 → `ACTION_CREATE_DOCUMENT` 选保存位置（默认初始位置指向 Download；`.tar.gz` 默认文件名后缀 `.tar.gz`）→ 内容先复制到应用缓存 staging → `Native.nativeCompress`（进度回调 `onProgress(done,total)` 跨线程 attach JVM 回调到 UI 进度条/百分比 + **速度 / 预计剩余秒数**；`.fuck`/`.zip` 有中间百分比，`.tar.gz` 一次性 deflate 只在完成时更新）→ 流式写回目标 URI。
- 完成显示：`完成 · N 个文件 · 原始 → 压缩后 · 省 X%（压大时为 增大 X%）· T 秒 · codec · 已加密`，并记入「压缩报告」。
- 任务进行中按钮置灰禁用，「清空」等入口会被拦截；取消保存框后状态栏「已取消压缩」。

**浏览 · 解压页**
- 打开压缩包（任意文件，自动嗅探 .fuck/.zip/.tar/.tar.gz）→ 复制到缓存 `cache/arc/`（每次打开新包先清旧副本，Activity 销毁也清，只保留当前包）→ `Native.nativeOpen`（惰性 `ArchiveReader` 会话）。**最近打开**：成功打开过的归档（最多 8 个，界面显示 5 个）记在 SharedPreferences 并 `takePersistableUriPermission`，没开包时显示在浏览页顶部，点一下直接重开（「清除」可清空）。
- **包内文件夹逐级浏览**：列表只显示当前目录的直接子项（文件夹在前），顶部信息栏显示 `包名 · 格式 · N 条 · 位置 /当前/路径 · 已加密`；点文件夹进入，点「↑ ..（上一级）」或系统返回键回上一级（返回键优先清搜索、再退目录、最后退出 App）。
- **搜索与排序**：搜索框按名称/路径即时过滤（平铺显示命中项及所在路径）；「排序」按钮在 名称 / 大小(降序) / 类型 之间切换。
- 长按文件行弹出「预览 / 另存为…」；**单条目另存**：系统保存框（默认 Download）→ `nativePreview(entry, size)` 取全量（≤64 MB，超过提示改用解压全部）→ 写入所选位置。
- 预览：文本（UTF-8/UTF-16 BOM 优先、GBK、ISO-8859-1，≤256 KiB，超长在正文开头标「【仅显示前 X / 共 Y】」）；图片（PNG/JPG/GIF/BMP/WebP 魔数，后台线程解码，>40M 像素拒绝、大图降采样到 ≤2048、OOM 转中文提示；失败/截断降级十六进制并如实标注长度）；二进制十六进制（前 4 KiB，横向可滚动，标注「前 4.0 KB / 共 X」）。预览对话框有「另存为…」按钮。
- **测试归档（校验哈希）**：把整包解到应用缓存并逐文件校验 CRC32 + SHA-256（.fuck）/ 解码校验（zip/tar），带百分比进度，可取消；通过弹「全部 N 个文件校验一致」。
- **解压全部到…**：系统目录选择器 → `Native.nativeExtractProgress` 并行解码（带百分比进度 + **取消**：解码阶段由 Rust 原子标志中止，写入 SAF 阶段由 Kotlin 在文件间检查）→ `DocumentsContract.createDocument` 递归写入所选文件夹；完成弹窗「共解压 N 个文件」（纯空目录包提示没有文件可写出、空目录结构已建）；同名由系统自动改名（`docs (1)`）。
- 加密包：缺密码提示「这个压缩包已加密，请输入密码」，错误密码「密码错误，请重试」，`decrypt failed`（AEAD 分不清错密码与损坏）提示「密码错误，或压缩包已损坏」；空密码/取消回状态。打不开时清空旧列表/会话不留残留。
- 错误中文化：`friendlyError()` 把常见 core 英文报错（密码/校验失败/路径不安全/zip64/找不到文件/写入失败/压缩包损坏等）映射成中文，未命中时显示原文。

## 架构

```
MainActivity.kt  — UI（两页 tab、卡片、chip、ListView、对话框）+ SAF 读写 + 后台 Thread + runOnUiThread
Native.kt        — external fun 声明（System.loadLibrary("fuck_core")）
libfuck_core.so  — crates/fuck-android（Rust，JNI）：
   nativeVersion() -> "0.4.0"
   nativeOpen(path, pw) -> JSON {format, items:[{path,dir,size,mtime,comp,method}]}   （存静态 SESSION: Option<ArchiveReader>）
   nativeClose()
   nativePreview(entry, maxBytes) -> byte[]?        （ArchiveReader::preview_entry_cb，前缀读取）
   nativeCompress(inputs[], out, format, strategy, level, pw, Progress?) -> JSON {raw,out,files,elapsed_ms,codec,encrypted}
                                                   （fuck_core::compress_cb；Progress 用 GlobalRef + attach_current_thread 回调）
   nativeExtractProgress(archive, outdir, pw, Progress?) -> int  （fuck_core::extract_cb：并行解段+逐条校验写入，进度字节数，取消返回 -1）
   nativeCancelExtract()                              （置原子取消标志，线程安全）
   错误统一 throw java.lang.Exception（消息来自 fuck-core，部分为英文原文，界面中英混排）
```

## 构建

```bash
# Git Bash 里，一条命令：
bash /d/claude/fuck/scripts/build-android.sh
```
环境变量：`APP`（Android 工程目录，默认 `/d/claude/fuck-android`）、`NDK`（默认 `D:/android-sdk/ndk/android-ndk-r27c/toolchains/llvm/prebuilt/windows-x86_64/bin`）、`JAVA_HOME_ANDROID`（默认 `C:\jdk17_full\jdk-17.0.12+7`）、`RUSTUP_HOME`/`CARGO_HOME`（默认 `D:/rustup`、`D:/cargo`）。它做的事：
1. `rustup target add aarch64-linux-android x86_64-linux-android`（两 target 缺哪个补哪个；rsproxy 镜像）
2. `cargo build --release -p fuck-android --target aarch64-linux-android` 和 `x86_64-linux-android`；链接器用 NDK r27c 的 `aarch64-linux-android26-clang.cmd` / `x86_64-linux-android26-clang.cmd`，并带 `CARGO_TARGET_*_RUSTFLAGS="-C link-arg=-Wl,-z,max-page-size=16384"`（NDK r27c 默认 4KB 对齐，不加的话 16KB 页设备 dlopen 失败）
3. 拷 `libfuck_core.so` 到 `app/src/main/jniLibs/{arm64-v8a,x86_64}/`
4. `JAVA_HOME=C:\jdk17_full\jdk-17.0.12+7 ./gradlew assembleRelease`（Gradle 9.8.1 腾讯镜像 wrapper，带 `distributionSha256Sum`；AGP 9.4.1 内置 Kotlin；`sdk.dir=C:/Android/Sdk`）→ 拷到 `dist/Fuck压缩-Android-v0.4.0.apk`

## 签名

- 私钥/口令**不入库**：`keystore/fuck.jks` 与 `keystore.properties` 都在 `.gitignore` 里（此前 commit 历史里有过一份，若仓库要公开请重写历史或换新 keystore）。`keystore.properties`：
  ```
  storeFile=keystore/fuck.jks
  storePassword=<口令>
  keyAlias=fuck
  keyPassword=<口令>
  ```
  缺这个文件时 `assembleRelease` 会直接报「缺少 keystore.properties」。
- APK 不逐字节可复现：AGP 会在 `META-INF/version-control-info.textproto` 里注入 git revision、签名块里带 SDKP 元数据；`dist/` 不入库所以工作树不会因此变脏。

依赖：Android SDK（`C:\Android\Sdk`，platforms android-37.0、NDK r27c 或 29、build-tools 36 用于 apksigner）、JDK 17（必须带 jlink 的 `C:\jdk17_full\jdk-17.0.12+7`）、Rust stable + 两个 android target。

## 实测（2026-12-19，Android 15 x86_64 模拟器 `sgtest`，`-no-window -gpu swiftshader_indirect`，adb + uiautomator 驱动）

- 安装启动正常，头部「Fuck压缩 v0.4.0」来自 JNI `nativeVersion()`，中文/图标渲染正常。
- 压缩：`hello.txt` 9.2 KB → 479 B（mixed，94.9%）；`bigtext.txt` 768 KB → 60.6 KB（0.7s，均衡 FCM-Lite）；中文文件名 `中文文件.txt` → `中文文件.fuck`（438 B）；「添加文件夹」`docs`（带密码 `pw99`，2 层子目录）→ 673 B 已加密。
- 宿主 CLI 交叉验证（adb pull 后用 `fuck.exe t/x`）：全部条目数/大小正确、解压 SHA-256 与原始一致；加密包用 `-p pw99` 解开哈希一致。
- `.zip`（126,224 B）与 `.tar.gz`（126,230 B）经 app 压缩后用 python `zipfile`/`tarfile` 读出且内容哈希一致。
- 浏览：打开加密 `pre_enc.fuck` → 密码 dialog → 错密码「密码错误，请重试」→ 对密码列出 4 条；文本/JSON 预览正确；打开 `pre_media.zip`（3 条）→ `photo.png` 图片预览 160×100、`rand.bin` 十六进制预览；`解压全部到…` 选 `fucktest` 并 Allow → 「共解压 2 个文件」→ 设备上 `docs/` 文件哈希与原始一致（同名目录时系统自动改名 `docs (1)`）。
- APK `apksigner verify --print-certs` 通过（CN=Fuck Compress），包内含 `lib/arm64-v8a/libfuck_core.so`、`lib/x86_64/libfuck_core.so`。

### 功能补齐后复验（2026-12-19 晚，模拟器 emulator-5556，新 APK 约 1.6 MB）

- 包内文件夹浏览：`tree.fuck`（data/docs/sub 三层）根 → data → docs → sub 逐级进入，信息栏「位置 /data/docs/sub」，点「↑ ..（上一级）」和系统返回键逐级后退正常。
- 搜索「photo」→ 1 条命中并显示 `/data/docs/sub` 路径；排序按钮 名称→大小→类型 循环生效。
- 测试归档：`测试通过 · 全部 5 个文件校验一致（CRC32 + SHA-256）`。
- 解压进度：352 MB 原始（FCM-Lite）归档解压时面板显示「正在解压… 49%」；解码中点「取消」→ 状态「已取消解压」且未产生输出文件。
- 压缩 8.26MB 文本：完成 660.2 KB（省 92.2%，2.2s）；⋮ → 压缩报告 弹出完整报告；关于/帮助对话框正常。
- 长按 `hello.txt` → 「另存为…」→ 保存到 Download/hello.txt，设备端 SHA-256 与原始一致。
- 最近打开：重启 App 后浏览页显示「最近打开 ▸ cancel3/cancel2/cancel/tree」，点 `cancel3.fuck` 经持久授权直接重开成功。
- `cargo test -p fuck-core --release`：Windows 36 + 15（新增 `extract_cb_progress_and_cancel`）。

### 第 7 轮 QA 修复后复验（2026-12-19 晚，APK 1,577,265 B / SHA-256 `46808cf8…64bc5`）

- 状态栏：Android 15 下 header 蓝条延伸到状态栏后、白色图标对比度正常（截图核对）。
- 密码框显示为 `••••••`（压缩页与密码对话框，UI dump 验证 `password=true`）。
- 保存框初始目录为 Download；`.tar.gz` 默认文件名 `small.tar.gz`；取消后状态栏「已取消压缩」；压大文件显示「增大 547.1%」。
- 9.5 MB 密文（10 个 1MiB 块）的加密包（宿主 CLI 造，store 策略）在 App 里正确打开、预览、解压，`rnd.bin`/`note.txt` 设备端 SHA-256 与原始一致。
- `mixed.fuck`：UTF-16LE BOM 文本预览为文本；606 KB 文本预览开头显示「【仅显示前 256.0 KB / 共 606.4 KB】」。
- 压缩完成后 `cache/` 无 stage_*/out_* 残留；`cache/arc/` 只剩当前打开的 `mixed.fuck`。
- `cargo test -p fuck-core`：Windows 36 + 14、WSL Linux 36 + 15 全过（含新增 9.5MB 多块加密往返与 POSIX 合法文件名用例）。

## 已知限制 / 后续

- **arm64-v8a 只有编译验证，未在真机跑**（模拟器是 x86_64）；真机（vivo/Android 16 等）待验收。16KB 页对齐已加但只在模拟器上验证过加载。
- 压缩没有取消按钮（core `compress_cb` 无取消回调）；解压/测试可取消（取消解压时已写入 SAF 的文件保留，不自动删）。
- `.tar.gz` 压缩没有中间百分比（一次性 deflate）；解压 zip/tar/tgz 的进度按文件推进（先在内存解码整包）。
- 单条目另存 ≤64 MB（整条走 JNI 字节数组，过大请「解压全部到…」）。
- 压缩时内容会复制到应用缓存（约等于原始大小）；超大文件夹（>1 GB）需注意剩余空间。
- 保存位置默认在 Download，若用户手动改到「正在压缩的文件夹内部」，压缩包会把自己那个 0 字节占位文件也压进去（Android SAF 先建目标文件所致）；解压只写新文件，目标有同名目录时系统自动改名（不会合并/覆盖）。
- 错误详情：已做常见错误中文映射，未命中的底层报错仍会显示英文原文。
- 仅中文文案（硬编码，无 strings.xml / 多语言 / RTL 适配）；已加自适应图标（mipmap-anydpi-v26 + 手绘墨迹前景）。
- 仍缺桌面版功能：无压缩取消、无分卷、无内置编辑器；未做 `ACTION_VIEW`/`SEND` 接收、armv7、Material You。
- 后台压缩时切到别的 App，系统可能冻结进程直到回到前台（无前台服务）。
- 大文本预览一次性把 ≤256 KiB 塞进 TextView（2MB 文本实测 ~4s、PSS 涨 ~44MB，关闭后内存回收不及时，属已知体验问题）。
- 最近打开依赖 SAF 持久授权：用户清 App 数据/卸载或源文件被移走后该条失效，点开会提示打不开。
