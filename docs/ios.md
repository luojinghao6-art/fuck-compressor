# Fuck压缩 · iOS 端（`D:\claude\fuck-ios`，2026-12-19）

Windows 上不带 Mac / Xcode 打出的 arm64 `.ipa`：与桌面 / Android 同一套 `fuck-core`（Rust），
通过 `crates/fuck-ios`（C ABI staticlib）接到纯 Objective-C（UIKit 纯代码，无 Storyboard / Swift / 第三方库）的 App。

## 产物

- `D:\claude\fuck-ios\dist\FuckCompressor.ipa`（同内容副本 `FuckCompressor-0.4.0-arm64.ipa`），约 0.53 MB（build 4，554,148 B，
  sha256 `b190cdfabb010752375a8bf9374a229263e3de2ce225435fbb4010aacf9f6e36`）：
  `Payload/FuckCompressor.app/{FuckCompressor, Info.plist, PkgInfo, Icon-20@2x, Icon-20@3x, Icon-29@2x, Icon-29@3x, Icon-40@2x, Icon-40@3x, Icon-60@2x, Icon-60@3x, Icon-76@2x}`
- 可执行文件 arm64 / `MH_EXECUTE` / `platform=2 (iOS)` / minos 15.0.0；依赖全部是 `/System/Library/...` 与 `/usr/lib/...`（见下方静态核对输出）。
- bundle id `com.fuck.compressor`，显示名「Fuck压缩」，版本 0.4.0 (build 4)，仅 iPhone 竖屏，min iOS 15.0。
- ipa **不签名**，用 Sideloadly / AltStore / Sidewinder 拖进去自动重签（免费 Apple ID 签名 7 天过期，需每 7 天续签；Bundle ID 要能对上描述文件，工具一般会自动改）。上架 App Store 需 Mac/CI 正式签名，本工具链不做。

## 架构

```
crates/fuck-ios/                (主仓，Rust staticlib 名 libfuck_core_ios.a)
  src/lib.rs                    C ABI 薄封装：fuck_version / fuck_open / fuck_close / fuck_free_string /
                                fuck_free_bytes / fuck_preview / fuck_compress / fuck_cancel_extract / fuck_extract
                                + 1 个 host 可跑的测试 c_abi_roundtrip_compress_open_preview_extract_encrypted
D:\claude\fuck-ios\
  src/FKCore.h / FKCore.m       C ABI 的 ObjC 包装（进度 trampoline、错误缓冲→NSError、JSON 解析）+ 公共工具：
                                FKHuman / FKFriendlyError / FKHexDump / FKDecodeText / FKLooksLikeImage /
                                FKIsLikelyBinary / FKDecodeImage（ImageIO：>40M 像素拒绝、≤2048 缩略图）/ FKSanitize
  src/FKRootVC.h / FKRootVC.m   全部界面 + 逻辑（~2100 行，纯代码 UIKit）：
                                顶栏（图标+标题+版本+⋮ 菜单）、两页签（压缩 / 浏览 · 解压）、
                                FKEntryCell 列表单元、FKTextPreviewVC（文本/hex，hex 横向滚动）、FKImagePreviewVC、
                                文档选择器、压缩/解压/测试/另存/预览/最近打开/密码框/Toast/错误中文映射
  src/main.m                    FKAppDelegate + main（UIWindow + FKRootVC）
  tools/patch_ar.py             把 rustc 产的 aarch64-apple-ios 静态库逐成员的平台命令改写成 macOS（链接期用，见下）
  icon.png                      = assets/icon/fuck_1024.png（打包脚本切 Icon-*.png）
  build/ dist/ link/            构建中间物 / ipa / 平台改写后的静态库副本（均不入 git）
scripts/build-ios.sh            (主仓) 一键：cargo build -p fuck-ios --target aarch64-apple-ios → patch_ar →
                                调 ios-ipa 工具链 build_ipa.sh → dist/*.ipa + verify_ipa 自检
```

### C ABI 对应关系（`crates/fuck-ios/src/lib.rs` ↔ `FKCore.m`）

| C | 语义 |
|---|---|
| `const char *fuck_version()` | 静态字符串 `"0.4.0"`（`CARGO_PKG_VERSION`） |
| `char *fuck_open(path, password, err, cap)` | `fuck_core::list` + `ArchiveReader::open` 存入全局 `SESSION: Mutex<Option<Session>>`；返回 JSON `{"format","items":[{"path","dir","size","mtime","comp","method"}]}`；失败 NULL+err |
| `void fuck_close()` | 清空 SESSION |
| `uint8_t *fuck_preview(entry, max_bytes, &out_len, err, cap)` | `ArchiveReader::preview_entry_cb` 前缀读取；返回堆 buffer 由 `fuck_free_bytes(p,len)` 释放；空条目返回 NULL 且 err 为空 |
| `char *fuck_compress(inputs[], n, out, format, strategy, level, pw, cb, ctx, err, cap)` | `fuck_core::compress_cb`；进度回调 80ms 节流（首/末必达）；返回 `{"raw","out","files","elapsed_ms","codec","encrypted"}` |
| `int64_t fuck_extract(archive, outdir, pw, cb, ctx, err, cap)` | `fuck_core::extract_cb`（并行解段 + 逐条校验写盘）；≥0 文件数 / -1 取消 / -2 错误 |
| `void fuck_cancel_extract()` | 置原子取消标志（任意线程可调） |

`format` 取值 `fuck` / `zip` / `tgz`，`strategy` 取值 `balanced` / `size` / `lzc` / `store`（与 Android JNI 一致）。

### 窗口上的工具链修补（都在本机可复现）

1. **`autostub.py`（ios-ipa 共享工具）`defined` 判定 `val != 0` 是错的**：可重定位 `.o` 里每个 section 从地址 0 开始，
   rustc/ld64 写的成员里 section 首个符号 `n_value == 0`，导致把静态库里几十个已定义符号（`___addtf3`、`__rust_alloc`、`compiler_builtins`
   的 `f128` 等）报成 missing。改成 `ntype != 0` 即修。修前 `report.json` 里 `missing` 29 个，修后 0 个。
2. **`autostub.py` 解析 tbd v4 的 `objc-eh-types:` / `weak-def-symbols:` 等段**：`@try/@catch (NSException *)` 会引用
   `_OBJC_EHTYPE_$_NSException`，SDK 的 tbd 把它列在 `CoreFoundation.tbd` 的 `objc-eh-types: [ NSException ]`，
   原解析只读 `symbols:`/`objc-classes:` → 链接 undefined。现在 `EH:<Name>` 映射到 `_OBJC_EHTYPE_$_<Name>`，
   并一并解析 `weak-def-symbols` / `weak-symbols` / `reexported-symbols` / `thread-local-symbols`。
3. **Rust 静态库成员是 iOS 平台目标文件**：Zig 的 macOS-target 链接器遇到 `LC_VERSION_MIN_IPHONEOS` 直接
   `invalid platform: aarch64-ios`。`tools/patch_ar.py` 不重写归档，只在原地把每个 Mach-O 成员的
   `LC_VERSION_MIN_IPHONEOS (0x25) → LC_VERSION_MIN_MACOSX (0x24)`（version/sdk 写 12.0.0）或 `LC_BUILD_VERSION.platform → 1`；
   命令长度不变所以符号表 / 长名 / 偏移全部保持有效；链接后再由 `patch_platform.py` 把最终可执行文件改回 iOS(2)+minos 15.0。
4. **rustup `target list --installed` 不认这份手动装进去的 `aarch64-apple-ios` std**（`target add` 会冲突回滚），
   构建脚本改成先看 `$RUSTUP_HOME/toolchains/stable-x86_64-pc-windows-gnu/lib/rustlib/aarch64-apple-ios` 目录在不在。
5. `MSYS2_ARG_CONV_EXCL='*'` 下给原生 python 的路径必须是 `pwd -W` 的 `D:/...` 形式（脚本里 `APP_W`）。

## 功能（与 Android v0.4.0 功能对齐）

- **顶栏**：手绘图标 + 「Fuck压缩」 + `v0.4.0`（来自 `fuck_version()`）+ `⋮`（压缩报告（最近一次）/ 关于 / 使用帮助）。
  压缩报告存在内存里，内容：输出文件、压缩方式、文件数、原始大小、压缩后、压缩率、编码、加密、用时。
- **压缩页**：添加文件（系统文件选择器多选）/ 添加文件夹（文件夹选择器）/ 清空；选中后立即复制进 `Caches/picked/`（状态栏「正在复制到应用缓存…」），
  列表显示已选名称。格式 chips `.fuck 自研` / `.zip` / `.tar.gz`；方式 chips `均衡·推荐`(balanced=FCM-Lite) / `极限`(size=FCM) /
  `快一点`(lzc) / `不压缩`(store)；密码框（可选，掩码；切到非 .fuck 时禁用但保留内容，点开始压缩提示「密码只支持 .fuck 格式」）。
  「开始压缩」→ 后台 `fuck_compress`（进度条 + 百分比 + 速度 + 预计剩余秒数）→ 完成后用系统导出框选保存位置（默认文件名 `首个输入名(去扩展名).fuck/.zip/.tar.gz`）→
  完成行「完成 · N 个文件 · 原始 → 压缩后 · 省/增大 X% · T 秒 · codec · 已加密」，状态转绿 + Toast + 记入报告；取消保存框 → 「已取消压缩」。
- **浏览 · 解压页**：打开压缩包（任意文件，核心自动嗅探 .fuck/.zip/.tar/.tar.gz；选中后用安全作用域 URL 复制到 `Caches/arc/<名>`，
  每次打开先清旧副本）→ 加密包弹密码框（空密码 / 取消回状态；`decrypt failed` 提示「密码错误，或压缩包已损坏」；`wrong password` 提示「密码错误，请重试」；
  其它 `password/decrypt/密码/kdf` 错误提示「这个压缩包已加密，请输入密码」）。
  **最近打开**：从选择器打开成功的归档把 `NSData` 书签存 `NSUserDefaults`（最多 8 条，界面显示 5 条，没开包时显示在顶部，「清除」可清空，点一条解析书签重开）。
  **包内目录浏览**：隐式目录合成、文件夹在前、`..（上一级）` 行、点文件夹进入；信息栏 `包名 · 格式 · N 条 · 位置 /路径 · 已加密`。
  **搜索**（名称/路径即时过滤，平铺显示命中项与父路径）、**排序**（名称 / 大小降序 / 类型）。
  **预览**：点文件 → 文本（UTF-8 / UTF-16 BOM / UTF-8 去尾部 1–3 字节 / GB18030 / Latin-1；≤256 KiB，截断标【仅显示前 X / 共 Y】）、
  图片（PNG/JPG/GIF/BMP/WebP 魔数，ImageIO 后台解码：>40M 像素拒绝、≤2048 缩略图，失败/超限降级十六进制并标注）、二进制十六进制（前 4 KiB 横向滚动）。
  预览页（导航栏 关闭 / 另存为…）**长按文件行** → 预览 / 另存为…。**单条目另存** ≤64 MB：读到缓存 → 导出框保存。
  **测试归档（校验哈希）**：`fuck_extract` 到 `Caches/test_*` 后删除，逐文件 CRC32 + SHA-256，百分比进度 + 取消；通过弹「全部 N 个文件校验一致」。
  **解压全部到…**：选目标文件夹（安全作用域 URL）→ `fuck_extract` 到 `Caches/ex_*`（百分比进度 + 取消按钮 → `fuck_cancel_extract`，-1 即取消）→
  递归写入所选文件夹（同名自动 `name (1)`；取消时在文件间检查并在完成文案里说明「已写入的部分文件保留在目标文件夹」）；空包文案「没有文件可写出…」。
- **错误中文化**：`FKFriendlyError()` 与 Android `friendlyError()` 同一套映射，未命中显示原文；弹窗用顶层 presenter，避免被其它 modal 吞掉。
- 全程不联网、不申请权限（文件全部经系统文件选择器授权）。

## 构建

```bash
# Git Bash，一条命令：
bash /d/claude/fuck/scripts/build-ios.sh
```
做的事：`cargo +stable-x86_64-pc-windows-gnu build --release -p fuck-ios --target aarch64-apple-ios` →
`python patch_ar.py libfuck_core_ios.a 1 link/libfuck_core_ios_mac.a` → 若 `fuck-ios/icon.png` 不在则从 `assets/icon/fuck_1024.png` 拷 →
`EXTRA_STATIC_LIBS=link/libfuck_core_ios_mac.a VERSION=0.4.0 APP_DISPLAY="Fuck压缩" bash D:/claude/ios-ipa/tools/build_ipa.sh D:/claude/fuck-ios FuckCompressor com.fuck.compressor 15.0` →
复制为 `dist/FuckCompressor-0.4.0-arm64.ipa`。`build_ipa.sh` 每次 `rm -rf build/`，所以改写后的静态库放 `link/` 不放 `build/`。

当前产物（build 4）：`FuckCompressor.ipa` 554,148 B，`sha256 b190cdfabb010752375a8bf9374a229263e3de2ce225435fbb4010aacf9f6e36`
（exe 1,156,704 B；最终以你本地 `dist/` 里 verify 输出为准）。

## 实装问题记录

### build 1 真机：文件 / 文件夹选择器里的条目全是灰的，点不动

真机装 build 1 后「添加文件 / 添加文件夹」弹出的系统文件选择器里条目不可选。原因：两个导入选择器用了
`initForOpeningContentTypes:… asCopy:NO`（open-in-place 模式），而 open-in-place 要求：
1. Info.plist 有 `LSSupportsOpeningDocumentsInPlace = YES`（否则系统不允许就地打开，条目全禁用）；
2. 应用在 `CFBundleDocumentTypes` 里声明了它能打开的类型 —— 选择器只放行「类型符合已声明 UTI」的条目，
   我们之前用的是通用模板 Info.plist，既没有这个键也没有声明，所以所有文件/文件夹都被禁用。

build 2 修复（两层）：
- `D:\claude\fuck-ios\Info.plist` 覆盖模板：加 `LSSupportsOpeningDocumentsInPlace`、`UIFileSharingEnabled`，
  `CFBundleDocumentTypes` 声明 `public.item` / `public.folder` / `public.data` / `public.content` / `public.archive` /
  `public.text` / `public.image` / `public.zip-archive` / `public.tar-archive` / `org.gnu.gnu-zip-archive` / `com.fuck.archive`，
  并 `UTExportedTypeDeclarations` 导出 `com.fuck.archive`（扩展名 `.fuck`）。build_ipa.sh 检测到 app 目录自带 Info.plist 会整份替换模板。
- 压缩页的「添加文件 / 添加文件夹」改成 **导入模式 `asCopy:YES`**：系统直接把选中的文件/文件夹复制进 App 沙盒临时目录，
  不依赖 open-in-place 权限与已声明类型（反正我们本来就要复制进 `Caches/picked/`）。
- 打开压缩包（要存书签做最近打开）与「解压全部到…」选目标文件夹仍用 `asCopy:NO`，依赖上面的 plist 声明；文件夹选择器另需 `public.folder` 已声明。
- `CFBundleVersion` 升到 2（`scripts/build-ios.sh` 的 `BUILDNO` 默认值）。

### build 2 真机：一点击就闪退（build 3 回退 + 内置崩溃日志）

build 2 把「添加文件 / 添加文件夹」改成了导入模式 `asCopy:YES`（build 1 的 open-in-place 选择器至少能正常弹出、不会崩）。真机一点就闪退，最可能是 `asCopy:YES` 这条路（或它 + `allowsMultipleSelection`/文件夹类型的组合）在设备上炸了。build 3 处理：
- 「添加文件 / 添加文件夹」改回 `asCopy:NO`（open-in-place）——靠 build 2 已加好的 `LSSupportsOpeningDocumentsInPlace` + `CFBundleDocumentTypes` 让条目可选；列目录/打开压缩包/解压目标文件夹本来就都是 `asCopy:NO`，现在四个打开类选择器统一。
- 选择器 delegate、`handlePickedURLs` 包 `@try/@catch (NSException *)`：ObjC 异常不再直接杀进程，改为弹窗显示 `name: reason`。
- 新增 `src/FKCrash.h/.m`（`main()` 最开头 `FKCrashInstallHandlers()`）：`NSSetUncaughtExceptionHandler` 写 `name/reason/callStackSymbols`；`SIGABRT/SIGSEGV/SIGBUS/SIGILL/SIGFPE/SIGTRAP` 处理函数用 `backtrace` + `backtrace_symbols_fd` 写信号号与栈帧再恢复默认动作重抛（系统崩溃报告照常生成）。写到 `<Documents>/fk_last_crash.txt`；下次启动 `viewDidAppear` 若发现该文件，弹窗「上次运行崩溃了」显示内容并删除文件（`UIFileSharingEnabled` 下也可在「文件 → 我的 iPhone → Fuck压缩」里看到它）。
- 如果再闪退：重开 App 把弹窗截图发来（或看上面那个 txt）；若连启动都崩（弹窗都出不来），还能用电脑的崩溃日志：`%APPDATA%\Apple Computer\Logs\CrashReporter\MobileDevice\<设备>` 或手机 设置 → 隐私与安全性 → 分析与改进 → 分析数据 → `FuckCompressor-*.ips`。

如还有条目被禁用：先确认装的是 build 4（`⋮ → 关于` 会显示 `v0.4.0 (build 4)`，ipa 大小 554,148 B、sha256 b190cdfa…）。

### build 4（2026-12-20）：第 8 轮 QA（20 agent）修复

完整清单见 `docs/round8-ios-fixes-2026-12-20.md`（报告 `docs/qa-report-round8-ios-2026-12-20.md`）。要点：
- **Info.plist**：`CFBundleDocumentTypes` 补上必填 `CFBundleTypeRole=Editor`（缺它 LaunchServices 可能丢掉整条声明 → open-in-place 选择器全灰）；
  去掉 `UIFileSharingEnabled`（Documents 不再暴露给「文件」App）；`UIUserInterfaceStyle=Light`；UTI 补 mime-type。
- **FKCrash**：崩溃日志移到 `Library/Application Support/FuckCompress/fk_last_crash.txt`，信号 handler 改 `O_APPEND`（不再截断 NSException 报告）；
  加 `sigaltstack + SA_ONSTACK`、记录故障 `pc/lr/fp/sp`；Rust panic hook 把 panic 文本追加进同一文件；下次启动弹窗带「复制报告」按钮。
- **弹窗**：所有 `presentViewController` 收口到 `presentModal:retries:failure:`（等上一个弹窗收起再弹，失败兜底复位 busy）；
  busy 时禁用 ⋮ 菜单；错误弹窗统一走 `FKFriendlyError`。
- **内存/稳定性**：zip/tar 改为按需读盘（`ArchiveReader` 不再整包读入；zip 只读中央目录+条目区间，tar 只扫头部建索引）；
  zip/tar 预览只取前缀（deflate 走 `inflate_prefix` 流式截断）；`.fuck` 解码段缓存上限 48 MiB + `didReceiveMemoryWarning` 时 `fuck_drop_caches()`；
  worker 线程上限（均衡 4 / 极限 2 / 解压 4）；iOS 专属解压预算（总 raw ≤1 GiB、FCM ≤256 MiB、tar.gz ≤256 MiB、索引 ≤64 MiB）；
  压缩/解压前检查空间与输入体积（>300 MB 二次确认）；`beginBackgroundTask` + 任务期间禁止自动锁屏。
- **正确性**：大小写不敏感文件系统（Windows/iOS/macOS）统一做路径碰撞校验（`A.txt`/`a.txt` 拒绝解压）；
  `fuck_extract(outdir 空)` 报错；取消标志由 UI 在启动前 `fuck_reset_cancel()`（不再吞掉过早取消）；`fuck_free_bytes` 自带长度前缀；
  `fuck_preview_cb` 支持进度+取消（预览/另存大条目有进度、可取消）；SESSION 改为 `Arc<Mutex<Session>>`（预览不再卡 close/open）；
  `FKResetCancel`/`FKDropCaches`/`fuck_set_panic_log_path` 新导出；`FKExtract` 退出时复位取消标志。
- **工具链**：`build_ipa.sh` 改用 `-target aarch64-ios.$MIN_IOS`（zig 原先忽略 `-mios-version-min`，.o 实际 minos 是 18.0），
  最终 exe `LC_BUILD_VERSION` 的 `sdk` 改为 16.5（原先 27.0.0 与 plist 矛盾）；`rm -rf build/` 前校验路径；`make_icons.py` 把 alpha 合成到暖白底
  （原先透明圆角被压成黑角），补齐 20/29/40@3x 图标；`patch_platform.py` 支持第 5 参数 sdk。
- **UI/交互**：键盘遮挡处理（`UIKeyboardWillChangeFrameNotification` + inset + 滚动到密码框 + 点空白收起）；
  深色模式强制浅色外观；Dynamic Type（`UIFontMetrics` + 表格自动行高）；底栏避让 Home 指示条；空归档信息栏/空状态；
  GB18030 截断重试；ANSI 日志不再误判二进制；超长单行插入换行；图片阈值 16 MP、副标题显示原图尺寸、超限/失败降级十六进制；
  `Caches/fk` 私有工作目录启动清空、压缩完清理 picked；同名文件按源路径去重（不再按显示名丢文件）；
  压缩方式 chips 仅 .fuck 可选，zip/tgz 报告按真实算法标注；测试归档按格式如实标注（.fuck CRC32+SHA-256 / zip CRC32 / tar.gz gzip CRC32 / tar 仅结构）；
  书签在安全作用域内创建；解压目标 scope 提前打开；`UTTypeData` 选择器（不再能选到文件夹）；路径展示归一化（`\`、`./`）；
  支持「用 Fuck压缩 打开」（`application:openURL:`）；关于页显示 build 号。

## 静态核对（交付前必做）

```
python D:/claude/ios-ipa/tools/verify_ipa.py D:/claude/fuck-ios/dist/FuckCompressor.ipa FuckCompressor
```

必须 `RESULT: OK`：cpu arm64、filetype=2、platform=2、minos 15.0.0、deps 全是 `/System/Library/...` 或 `/usr/lib/...`、可执行 mode=755。
本次实际输出见提交说明。另外三项离线确认：
- `autostub` 报告 `missing = 0`；生成的 stub dylib 7 个（UIKit / Foundation / CoreFoundation / CoreGraphics / ImageIO / UniformTypeIdentifiers / libobjc.A），libSystem 按技能说明跳过。
- 链接后的可执行文件里 `_fuck_*` 全部是已定义符号（不是 undefined），即 Rust core + std 真的被链进去了（exe ~1.09 MB）。
- ObjC 源 `-Wall` 编译无我们代码的 warning/error；`cargo test -p fuck-ios`（host）C ABI 往返测试通过（压缩→错/对密码打开→预览截断→解压进度→取消→坏包错误，33 s）。

## 怎么装到 iPhone

1. 电脑装 [Sideloadly](https://sideloadly.io/)（Windows 版）并接上 iPhone；或者用 AltStore / Sidewinder。
2. 把 `FuckCompressor.ipa` 拖进去，Apple ID 填自己的（免费账号即可），Bundle ID 保持 `com.fuck.compressor`（被占用就改成 `com.fuck.compressor.你的名字`）。
3. 按提示在 iPhone 上：设置 → 通用 → VPN与设备管理 → 信任该开发者；iOS 16+ 还要开「开发者模式」。
4. 免费签名 7 天有效，过期后重新签一次即可（数据在 App 沙盒里不丢，除非卸载）。
5. App 未上架 App Store，没有 TestFlight。

## 权限 / 限制（别吹）

- **本机跑不了 iOS**：以上只有链接期/静态核对 + host 上 Rust 的 C ABI 测试。Swift/ObjC 界面、文档选择器、ImageIO、书签这些只在源码与 SDK API 层面核对过（`initForOpeningContentTypes:asCopy:`、`initForExportingURLs:asCopy:`、`UTTypeItem/Folder`、`NSURLBookmarkResolutionWithoutUI`、`monospacedSystemFontOfSize:` 等都在 iOS 16.5 SDK 头里确认存在），**没有真机/模拟器实跑**；首次真机若崩溃需要设备日志（Console.app 的 crash log）再修。
- 解释型「另存为 / 解压到」直接写所选文件夹（安全作用域 URL）；iCloud Drive 里带冲突的 folder provider 理论上该走 `NSFileCoordinator`，没做。
- 工作目录在 `Library/Caches/fk/`（picked/arc/out_*/ex_*/test_*/save_*），每次启动清空；压缩输出写进 `out_*` 再导出，所选输入先复制到 `picked/`，压缩完成后清理 picked。
- 压缩任务不可取消（与 Android 一致；只有解压/测试/预览/另存可取消）；`.tar.gz` 中间无进度、只在完成时跳到 100%（core 行为）。
- 单条目另存 ≤ 64 MB（超过提示用「解压全部到…」）；图片预览 >16 MP 像素拒绝并降级为十六进制、显示 ≤2048 px 缩略图（副标题显示原图尺寸）。
- 最近打开依赖系统书签；文件被移走/删除后点击会提示找不到。
- 无 iPad 布局（`UIDeviceFamily` 仅 1）、仅竖屏、无 armv7/模拟器 slice；支持「用 Fuck压缩 打开」已声明类型文件（`application:openURL:`）。
- iOS 端 core 走的是与桌面/Android 相同的 `fuck-core`；iOS 上并行线程封顶 4（极限 2），解压/预览/压缩的预算与上限比桌面紧（见上）。
- 写入 iCloud Drive / 第三方 File Provider 的文件夹未用 `NSFileCoordinator` 协调；写目标文件夹非原子（失败时提示已写入部分保留）。
- `ios-ipa/tools/` 不是 git 仓库：`autostub.py`、`make_icons.py`、`patch_platform.py`、`build_ipa.sh` 的修复只在本地磁盘，换机器需同步。
