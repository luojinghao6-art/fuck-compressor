# Fuck压缩 iOS v0.4.0（build 3）第 8 轮 QA — 20 agent 评估

- 日期：2026-12-20
- 范围：`D:\claude\fuck-ios`（ObjC App，build 3）、`D:\claude\fuck\crates\fuck-ios`（C ABI）、相关 `crates/fuck-core`、产物 `dist/FuckCompressor.ipa`（502,115 B，exe 实测 1,091,120 B，sha256 `bceeca15…4fe50`）、`Info.plist`、构建脚本与文档。
- 方法：20 个只读 agent 并行（A01–A20，各自报告在 `_qa/round8-ios/aNN/report.md`），外加 A19 在 Windows 主机上实跑 C ABI 动态测试（129 用例）、A11 实跑 `cargo test -p fuck-ios`、A01 重编译 4 个 .m 并重链验证逐字节一致。**无 Mac/Xcode/iOS 真机**，真机行为均为静态推理，未实跑。
- 严重级：**[C]** 真机崩溃/数据丢失/阻断级；**[M]** 功能缺陷或风险；**[L]** 小问题。

## 一句话结论

ipa 与当前源码一致、依赖与符号解析干净、ARC/线程/选择器内存层面没有必现闪退的硬伤；但存在 **6 类 C 级问题**（崩溃日志被自己覆盖、模态弹窗被丢后界面永久锁死、三处内存峰值可被 jetsam 杀、APFS 大小写冲突静默丢文件）和一条**很可能让 build 3 选择器仍然全灰的 plist 缺陷**（`CFBundleDocumentTypes` 缺 `CFBundleTypeRole`）。**build 3 先别急着真机验，修完 C + plist 再打 build 4。**

## C 级发现（已逐条在源码/二进制中复核）

### C1. FKCrash：未捕获 ObjC 异常报告被随后的 SIGABRT handler 以 `O_TRUNC` 覆盖
- 位置：`FKCrash.m:19-31` 写入 → `FKCrash.m:37` `open(g_crash_path, O_WRONLY|O_CREAT|O_TRUNC)` → `:69` 注册 SIGABRT。
- 机制：libobjc 调用 `NSSetUncaughtExceptionHandler` 回调后 `abort()` → SIGABRT → 本 App handler 用 `O_TRUNC` 重开同一文件，name/reason/异常栈被 `SIGNAL 6` + backtrace 截掉。
- 后果：真机再出 ObjC 异常闪退，看 `Documents/fk_last_crash.txt` 只有 `SIGNAL 6`，build 2 那种闪退照样查不出原因。
- 修：信号 handler 用 `O_APPEND`（或分开两个文件/加头标记），异常回调写完不删除。

### C2. 模态 present 被 UIKit 丢弃后 `busy` 永不复位 → 界面永久锁死（3 条路径，A05/A18 独立复现）
- 位置：`FKRootVC.m:952-958`（`presentExportAt` 固定 `[self presentViewController:…]`）、`:1167-1193`（`askPassword` 同）、`:2090-2102`（⋮ 菜单在 busy 时未禁用）、`:1105-1123`（`setBusy:` 不处理 menu）。
- 触发：① 压缩中/完成后点 ⋮ → 开「关于/使用帮助」→ 压缩完成的导出框或加密包密码框 present 被“已有弹窗”挡掉；② 长按「另存为…」在 ActionSheet dismiss 动画中 present 被丢；③ 密码仍错时第二次 `askPassword` 在首个弹窗 dismiss 中被丢。
- 后果：之后没有任何回调，只有杀进程。另 `showErrorAlert` 顶层 presenter 查找在过渡期会选错、`showAlert` 固定 self，弹窗被吞（M）。
- 修：统一 `fkPresentVC:` helper（等 `presentedViewController` dismiss 完成后再 present，失败重试/兜底复位 busy）；busy 时禁用 ⋮ 菜单；`askPassword` 路径同样加兜底。

### C3. zip/tar 条目预览先整条解压再截断 → 恶意/大条目 OOM 被 jetsam 杀
- 位置：`crates/fuck-core/src/lib.rs:977-984`（`zip_entry_from` / `tar_read_entry_bytes` 取整条后 `truncate_preview`，无视 `max_bytes`）；A11 M-3、A20 C2 同因。
- 后果：2MB 的 zip 可构造出 500MB–4GB 解压分配。iOS 侧预览先 `FKPreview(path, 4096)` 再 `FKPreview(path, 256KiB)`，等于整条解压两遍。
- 修：zip/tar 预览只解压/读取前缀（deflate 流式 inflate 到 max_bytes 停；tar 直接读条目 offset 前 max_bytes 字节并校验）；`fuck_preview` 透传 cap。

### C4. 压缩与解压/测试 .fuck 的内存峰值可在百 MB 级输入触发 jetsam
- 位置：`crates/fuck-core/src/archive.rs:87-130`（每个文件 `fs::read` 进 `Entry.data`）、`:150-166`（solid stream 再整份）、`format.rs:1011,1101-1117`（payload_comp/payload_blob/out 三份输出）、`fcm.rs:10-17`（每个 FCM Predictor ≈38MB 表，`format.rs:693` 最多 12 线程）、`format.rs:1161-1204/1233-1337`（解压整包读两遍 + 加密 8 线程）、`format.rs:1827-1990`（phase1 8 线程 PartialFcm + phase2 solid 整包拼接）。
- 后果：iOS 无 swap、jetsam 余量小；大文件夹/大归档压缩或解压可能直接被系统杀，UI 无提示、残留 Caches。A20 估算压缩峰值约为原始大小 × 2 再加输出副本与表。
- 修：iOS 路径限制输入总量/并行度（如线程封顶 4、FCM 表按需）、增加空闲空间与输入大小预检、压缩失败提示与 Caches 清理；至少先给压缩页做大小上限提示与 `beginBackgroundTask`。

### C5. 打开/浏览 zip/tar/tgz 整包常驻内存
- 位置：`crates/fuck-core/src/lib.rs:898-911`（`ArchiveReader::open` 对 Zip/Tar `fs::read` 整包；TarGz 整包解压后常驻）；`fuck-ios/src/lib.rs:156-168`（`fuck_open` 先 `list` 再 `open`，tar.gz 解压两遍）。
- 后果：几百 MB zip/tgz 一打开就占同等内存（tgz 是解压后大小），再叠加预览/另存的条目缓冲。
- 修：zip/tar 改为按需读取（zip 走中央目录 + 区间读；tar 按偏移读）；至少设打开大小上限并提示。

### C6. iOS APFS 大小写不敏感，但路径大小写冲突校验只在 `cfg(windows)` 生效
- 位置：`crates/fuck-core/src/archive.rs:277-306`（`validate_extract_paths` 的 casing 表整段 `#[cfg(windows)]`）；iOS 侧解压/测试落 `Caches/test_*`、`Caches/ex_*`、用户目标文件夹均在大小写不敏感 APFS。
- 后果：归档里同时有 `Docs/Readme.txt` 与 `docs/README.TXT` 时，解压/测试静默互相覆盖，测试还报「N 个文件校验一致」。A11 C-1 / A14 M2 / A09 M-5 独立命中。
- 修：把大小写冲突检测从 `#[cfg(windows)]` 改为 `cfg(any(windows, target_os = "ios", target_os = "macos"))`（或新增平台检测参数），冲突时拒绝解压并明确报错。

## 高优先 M（与 C 同级风险，建议同批修）

| # | 问题 | 位置 | 来源 |
|---|---|---|---|
| M1 | `CFBundleDocumentTypes` 缺必填 `CFBundleTypeRole` → LaunchServices 可能丢弃整条声明，build 3 的 open-in-place 选择器**仍可能全灰**（潜在阻断，两条独立命中） | `fuck-ios/Info.plist:73-94` | A02 M1、A06 M1 |
| M2 | 编译期 minos 实际是 **18.0**（`-mios-version-min=15.0` 被 zig 忽略），最终 exe 的 15.0 是链接后补丁改的；`LC_BUILD_VERSION.sdk=27.0.0` 与 plist `DTSDKName=iphoneos16.5` 矛盾；无 `UIApplicationSceneManifest` 在 iOS 26+ 有被按新 SDK 强制 UIScene 的启动风险 | `ios-ipa/tools/build_ipa.sh:64`、`patch_platform.py:26-32`、`build/obj/*.o`、`Info.plist:43-46` | A03 M2、A15 M-1/M-2、A02 M2 |
| M3 | 错误弹窗不走 `FKFriendlyError`（英文原文直出）；映射缺 `unrecognized archive format`、`zip: file too small`、加密 zip、坏中央目录；`not found` 误映射；`kdf` 类错误被当密码错误 → 死循环弹密码框 | `FKRootVC.m:1158-1165, 1565-1571`、`FKCore.m:155-173` | A09 M-2、A12 M-2/M-3、A18 M5/M6、A17 M-2 |
| M4 | 「测试归档」对 zip/tar/tgz 不做 SHA-256（tar 连逐文件校验都没有）却宣称「CRC32+SHA-256 校验一致」 | `FKRootVC.m:1901-1904`、`fuck-core/src/lib.rs:302-395` | A09 M-1、A18 M2 |
| M5 | 选文件按显示名去重：同名不同文件第二个被静默丢弃，缓存里留孤儿副本 | `FKRootVC.m:799-802, 1071-1093` | A08 M1、A18 M8、A17 M-3 |
| M6 | `Caches/picked`、`out_*` 跨启动不清理（`picked` 永不删，残留还会让归档名变 `xxx (1).xxx`） | `FKRootVC.m:487-527, 804-809, 861-948` | A08 M2、A17 M-1、A20 M3 |
| M7 | 选 `.zip/.tar.gz` 时「压缩方式」chips 不生效，完成行/报告仍按所选策略标注 | `FKRootVC.m:837-852, 928-933`、`fuck-core/src/lib.rs:170-181` | A08 M3、A18 M9 |
| M8 | `fuck_extract(outdir=NULL/"")` 写进进程 CWD 并返回 1 | `crates/fuck-ios/src/lib.rs:342-347` | A19 M F1 |
| M9 | 导出函数无 `catch_unwind` 且 release `panic=abort`，任何 panic = SIGABRT；`fuck_preview` 全程持 SESSION 锁阻塞 close/open | `crates/fuck-ios/src/lib.rs:120-355, 221-226` | A11 M-1/M-2 |
| M10 | 解压预算按桌面设（上限 4GiB/FCM 1GiB）+ 整文件读入，恶意小包可 OOM/塞满盘 | `fuck-core/src/format.rs:34-72, 425-457` | A14 M3、A20 M3 |
| M11 | 最近书签在 `startAccessingSecurityScopedResource` 前创建；解压目标 scope 拖到解压完才 start | `FKRootVC.m:984-991, 1963` | A09 M-3、A06 M3 |
| M12 | 取消竞态：`fuck_extract` 入口复位 `EXTRACT_CANCEL` 吞掉过早取消；`cancelRequested` 跨线程非原子 | `crates/fuck-ios/src/lib.rs:345`、`FKRootVC.m:426, 1853, 1975` | A05 M3/M5 |
| M13 | 无 `beginBackgroundTask`、无前后台处理、无自动锁屏控制，切后台/锁屏可能挂起或被杀 | `FKRootVC.m` 全文 | A05 M6、A20 M1 |
| M14 | 大 `.fuck` 条目预览/另存无进度、不可取消（FCM 单线程，256KiB 预览数秒、64MB 另存数分钟） | `FKRootVC.m:1736-1806, 2041-2086` | A09 M-7、A10 M4、A18 M11 |
| M15 | 40M 像素图片阈值偏高（峰值 200MB+）；图片副标题显示缩略图尺寸；超限图不降级 hex | `FKCore.m:266-289`、`FKRootVC.m:1832` | A10 M5/M6、A12 M-3 |
| M16 | GB18030 截断不做去尾重试（整页 Latin-1 乱码）；`FKIsLikelyBinary` 双向误判；256KiB 无换行单行 UITextView 卡顿风险 | `FKCore.m:219-258` | A10 M1/M2/M7 |
| M17 | `.fuck` 预览 FuckLazy decoded 缓存只增不减、无内存警告处理 | `fuck-core/src/lib.rs:505-612` | A10 M3、A20 M2 |
| M18 | `fk_progress_cb` 在 Rust 线程无 `@autoreleasepool`（进度字符串泄漏） | `FKCore.m:46-49` | A12 M1 |
| M19 | 键盘遮挡密码框/开始按钮；未适配深色模式；未适配 Dynamic Type；底栏未避让安全区 | `FKRootVC.m:636-647, 8-23, 31`、`:1202-1207` | A13 M1-M3、A17 M-4 |
| M20 | 空归档(0 条)打开后信息栏仍是占位文案，无空状态 | `FKRootVC.m:1364-1371` | A09 M-6、A13 M4 |
| M21 | 图标透明圆角被 `convert('RGB')` 压成纯黑 | `ios-ipa/tools/make_icons.py:49` | A02 M3 |
| M22 | `UIFileSharingEnabled` 把含栈地址的 `Documents/fk_last_crash.txt` 暴露给「文件」App | `Info.plist:69-72`、`FKCrash.m:11-31` | A14 M1 |
| M23 | FKCrash 其它：`ucontext` 被丢（无 PC/寄存器）、无 `sigaltstack/SA_ONSTACK`、`backtrace*` 非 async-signal-safe、Rust panic 文本丢失 | `FKCrash.m:29-51` | A04 M1、A07 M1-M3、A18 M4 |
| M24 | 目标目录写入非原子，失败/被杀害留半写且错误文案不告知；iCloud/FileProvider 写无协调，导出失败被误报「已取消」 | `FKRootVC.m:2001-2037, 1015-1026` | A20 M4/M5、A06 M4 |
| M25 | 选择器 `UTTypeItem` 过宽（添加文件能选到文件夹）、pickerMode 竞态；路径展示（`\`、`./`、`..`）与解压行为不一致 | `FKRootVC.m:816-830, 1388-1415` | A18 M10、A09 M-8、A06 M5 |
| M26 | 文档/脚本漂移：版本写 (1)、docs exe 大小两处矛盾（实测 1,091,120）、build-ios.sh 硬编码路径且 autostub.py 修复未入库、build_ipa.sh 的 `rm -rf build/` 无防护等 14 项 | `docs/ios.md`、`scripts/build-ios.sh` | A16、A01 |

## L 级（各自报告里，未逐一展开）

- A01 L×4：文档数字/版本、sdk 不一致、内嵌 ad-hoc 签名失效。
- A03 L×3：sdk/tool 字段、依赖库版本字段、STAB 残留本机路径。
- A04 L×6、A06 L×5、A07 L×5、A08 L×9、A09 L×11、A12 L×8、A13 L×9、A14 L×8、A15 L×4、A16 L×6、A17 L×5、A18 L×16、A19 L×5、A20 L×0（并入 M）。
- 共性：取消标志早到丢失、`fuck_free_bytes` len 契约脆弱、预览错误绕过中文映射、书签进 NSUserDefaults 备份、Caches 明文残留、无切后台遮罩、错误文案细节等。

## 核查通过（重点）

- **产物可复现**（A01）：4 个 .m 重编 .o 与 build/obj 逐字节相同，重链后可执行文件 sha256 与 ipa 内一致，两份 ipa 同哈希，git 工作区干净；`verify_ipa.py` OK。
- **二进制依赖**（A03）：8 个依赖全是真实 iOS 系统库路径，193 个导入符号 0 缺失，无 stub dylib、无 rpath、无弱导入、无 dlopen/AppKit；minos 15.0。
- **ARC/内存**（A04）：`-fobjc-arc`；block 全 weakSelf；选择器 delegate 存活；`FKProgressCtx` 跨调用有效；反汇编核对无 UAF。
- **线程**（A05）：无后台线程直接碰 UIKit；进度 80ms 节流、weak self；无锁重入/死锁。
- **C ABI 动态测试**（A19）：129 用例 126 过，701 个畸形/截断/篡改归档 0 崩溃，无 panic/死锁，err 缓冲全 NUL 终止，JSON 全合法，路径穿越全拦。
- **安全**（A14）：无网络调用、无多余权限键、无 Zip/Tar Slip、symlink 已处理、FFI 层签名一致。
- **iOS 15 API**（A15）：源码里用到的 API 最高 iOS 14，无必需 entitlement，重签可行；无 iOS 16/17+ 专属 API。
- **功能对齐**（A17）：与 Android v0.4.0 基本对齐（目录浏览/搜索/排序/测试归档/解压进度取消/最近打开/压缩报告等均已做；压缩取消两端同缺）。
- **文档/构建一致性**（A16/A01）：ipa 502,115 B / `bceeca15…` / build 3 / verify OK 与代码一致（文档里若干数字需更正）。

## 建议处置顺序（待拍板后执行）

1. **P0（先修再打 build 4 真机验）**：C1 FKCrash `O_TRUNC`、C2 present/busy 锁死（统一 helper + busy 禁用 ⋮）、M1 `CFBundleDocumentTypes` 补 `CFBundleTypeRole=Editor`（顺带核对所有 UTI 键）、M3 错误弹窗中文化 + `kdf` 误判、M2 minos/sdk 与 scene 风险评估、图标 alpha（M21）。
2. **P1（同轮）**：除 `CFBundleTypeRole` 外，C3/C4/C5/C6 四项内存/覆盖问题（至少加输入大小/空间预检 + 大小写冲突检测 + zip/tar 预览 cap + 解压上限），以及 M4–M8、M12、M13，并补 build 号显示（关于页显示 build 3/4）。
3. **P2**：其余 M（键盘、深色、Dynamic Type、图片阈值、缓存清理、进度/取消等）与文档同步（A16 清单）。
4. 修完重打 ipa → 更新 A16 文档与 SHA256SUMS → 真机用 Sideloadly/AltStore 安装，先只验选择器全灰是否恢复，再验 build 2 闪退点（选文件/文件夹导入），崩了把 `Documents/fk_last_crash.txt` 或 .ips 发回。

## 各 agent 报告

`_qa/round8-ios/a01/report.md` … `a20/report.md`（`_qa/` 已 gitignore；A19 含 `scripts/test_abi.py`、`scripts/test_malformed.py` 可复跑；A12 含 `analyze_errors.py`）。
