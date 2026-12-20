# 第 8 轮 QA 修复记录（iOS build 4，2026-12-20）

对应报告：`docs/qa-report-round8-ios-2026-12-20.md`（20 agent，`_qa/round8-ios/aNN/report.md`）。
新产物：`D:\claude\fuck-ios\dist\FuckCompressor.ipa`，**554,148 B**，sha256 `b190cdfabb010752375a8bf9374a229263e3de2ce225435fbb4010aacf9f6e36`，
exe 1,156,704 B，`CFBundleVersion=4`，`verify_ipa.py RESULT: OK`，autostub missing 0，`LC_BUILD_VERSION platform=2 minos=15.0 sdk=16.5`。

验证：`cargo test -p fuck-core --release` 36 unit + 15 integration 全过；`cargo test -p fuck-ios --release` 2 项（新增 zip/tar 前缀预览 + 大小写冲突拒绝 + 空 outdir + 早到取消）全过；
`cargo check --workspace --exclude fuck-android` 通过；桌面 `cargo build --release` 后 `scripts/regression_v2.py`、`scripts/cross_check.py` 全过。
真机仍**未跑**（无 iOS 运行时）。

## C 级

| 编号 | 问题 | 处理 | 位置 |
|---|---|---|---|
| C1 | FKCrash 未捕获异常报告被 SIGABRT handler `O_TRUNC` 覆盖 | 信号 handler 改 `O_APPEND`；异常报告与信号记录同文件追加；加 `sigaltstack`+`SA_ONSTACK`、记录 `pc/lr/fp/sp`；Rust panic hook（`fuck_set_panic_log_path`）把 panic 文本追加进同一文件；读失败不删文件 | `fuck-ios/src/FKCrash.m`、`crates/fuck-ios/src/lib.rs` |
| C2 | 模态 present 被丢 → busy 永不复位锁死（导出/密码/⋮菜单/长按） | 统一 `presentModal:retries:failure:`（等 `presentedViewController==nil && !isBeingDismissed`，0.12s 重试，超时回调兜底复位 busy 并提示）；busy 时禁用 ⋮；所有 present 点改走 helper | `FKRootVC.m` |
| C3 | zip/tar 预览先整条解压再截断 | `zip_preview_from_file`（store 取前缀 / deflate `inflate_prefix` 流式截断）、`tar_preview_index_file`（按 offset 读前缀）；`ReaderInner::TarGz` 前缀切片；`preview_entry_cb` 全程只取 `max_bytes` | `zip.rs`、`tar.rs`、`deflate.rs`、`fuck-core/src/lib.rs` |
| C4 | 压缩/解压 .fuck 内存峰值 jetsam | 线程上限 `fuck_core::set_max_threads`（均衡 4 / 极限 2 / 解压 4）；iOS 预算收紧（总 raw ≤1 GiB、FCM raw ≤256 MiB、索引 ≤64 MiB）；UI 压缩前查空闲空间与输入总量（>300 MB 二次确认）；解压前查空间；`beginBackgroundTask` + 禁自动锁屏；解码段缓存上限 48 MiB + 内存警告 `fuck_drop_caches()` | `format.rs`、`lib.rs`、`FKRootVC.m` |
| C5 | 打开 zip/tar/tgz 整包常驻内存 | zip：只读 EOCD+中央目录，条目按 local header 区间读盘（`zip_list_from_file`/`zip_entry_from_file`）；tar：`tar_index_file` 只扫头，`tar_read_index_file` 按区间读；`list`/`extract_cb`/`ArchiveReader`/`read_entry` 全部走文件版；tar.gz 仍整体解压但 iOS 限 256 MiB | `zip.rs`、`tar.rs`、`gzip.rs`、`fuck-core/src/lib.rs` |
| C6 | APFS 大小写不敏感但碰撞校验仅 `cfg(windows)` | `validate_extract_paths` 改为 `CASE_INSENSITIVE_FS = cfg!(any(windows, target_os="ios", target_os="macos"))`，碰撞报 `refusing to extract ... case-insensitive name collision` | `archive.rs` |

## 高优 M

| 编号 | 问题 | 处理 |
|---|---|---|
| M1 | `CFBundleDocumentTypes` 缺 `CFBundleTypeRole` | `Info.plist` 补 `CFBundleTypeRole=Editor`（并补 UTI mime-type） |
| M2 | 编译期 minos=18.0 / sdk=27.0.0 / 无 scene manifest | `build_ipa.sh` 改 `-target aarch64-ios.$MIN_IOS`（实测 .o minos=15.0.0）；`patch_platform.py` 第 5 参数写 `sdk=16.5`（exe sdk=0x100500）；已声明类型的 sdk 与 plist `DTSDKName` 一致，规避 iOS 26 新 SDK 强制 UIScene 的判定 |
| M3 | 错误弹窗英文、映射缺失、kdf 死循环 | `showErrorAlert` 统一走 `FKFriendlyError`；重写映射（unrecognized archive format / zip too small / bad central directory / encrypted zip / unsupported method / multi-disk / budget exceeded / case collision / gzip / ENOSPC…），去掉宽泛 `not found`；`isPasswordError` 不再把 `kdf` 当密码错误 |
| M4 | 测试归档对 zip/tar 谎称 SHA-256 | `verifyMethodLabel`：.fuck `CRC32 + SHA-256`、zip `CRC32`、tar.gz `gzip CRC32`、tar `结构检查（无校验和）`，状态栏/弹窗/帮助文案按格式如实说明 |
| M5 | 按显示名去重丢同名文件 | 以源路径 `src` 去重（`pickedHasSrc:`），缓存副本名用 `uniquePath` 结果，同名不同文件都保留 |
| M6 | Caches 残留 | 工作目录改为 `Library/Caches/fk/`，`viewDidLoad` 启动清空重建；压缩完成/取消后 `clearPickedAfterCompress` 清空 picked |
| M7 | zip/tgz 策略不生效却乱标 | 非 .fuck 时禁用方式 chips（`refreshStratChipsEnabled`）；报告按扩展名标注 `Deflate（zip，固定级别 9）` / `gzip -9（tar.gz）` |
| M8 | `fuck_extract(outdir=NULL/"")` 写 CWD | `fuck_extract` 校验 archive/outdir 非空 → -2「输出目录为空」 |
| M9 | 无 catch_unwind / preview 持锁 | 线程上限+全部入口校验；panic hook 落盘（release `panic=abort` 下 catch_unwind 无效，已改为可诊断）；`SESSION` 改 `Mutex<Option<Arc<Mutex<Session>>>>`，preview 克隆 Arc 后释放全局锁，`fuck_close` 不再被预览阻塞 |
| M10 | 解压预算桌面级 | iOS `MAX_RAW_ABS=1GiB`、`INDEX_RAW_ABS=64MiB`、`FCM_RAW_ABS=256MiB`、gzip 256MiB；UI 解压前空间检查 |
| M11 | 书签/scope 时机 | 书签在 `startAccessingSecurityScopedResource` 成功后才创建；解压目标 scope 在开始解压前打开、结束时关闭 |
| M12 | 取消竞态 | 新增 `fuck_reset_cancel()`，UI 启动任务前主线程调用；`fuck_extract` 进入时不再复位、返回时复位；`cancelRequested` 改 atomic |
| M13 | 前后台/锁屏 | `beginLongTask`/`endLongTask`（`beginBackgroundTaskWithName` + `idleTimerDisabled`），压缩/解压/测试/预览/另存均接入，`dealloc` 兜底 |
| M14 | 大条目预览/另存无进度不可取消 | 新导出 `fuck_preview_cb`（进度回调返回 0 取消）→ `FKPreviewCb`；预览与另存接入进度条/取消按钮；取消返回 `cancelled` |
| M15 | 图片 40M 阈值、副标题、超限不降级 | 阈值 16 MP（4096×4096）；`FKDecodeImage` 输出原图 `origW/origH`；副标题显示原图尺寸；超限/解码失败降级十六进制并注明原因 |
| M16 | GB18030 截断 / 二进制误判 / 超长单行 | GB18030 去尾 1–3 字节重试；`FKIsLikelyBinary` 把 `\b\t\n\f\r ESC` 视为文本控制符；`FKWrapLongLines(text,1024)` |
| M17 | FuckLazy decoded 只增不减 / 无内存警告 | `DECODED_CACHE_MAX = 48 MiB`，超限清掉其它已缓存段；`drop_caches()`；`didReceiveMemoryWarning` → `FKDropCaches()` |
| M18 | 进度回调无 autoreleasepool | `fk_progress_cb`/`fk_preview_progress_cb` 包 `@autoreleasepool` |
| M19 | 键盘/深色/Dynamic Type/安全区 | 键盘通知调整 `compressScroll` inset 并滚动到密码框、点空白收起；`UIUserInterfaceStyle=Light` + window `overrideUserInterfaceStyle`；`mkLabel`/cell 字体走 `UIFontMetrics`、表格自动行高；`pageBrowse`/`compressScroll` 底边改 safeArea |
| M20 | 空归档占位文案 | `rebuildBrowseList` 区分未打开/0 条：信息栏显示包名·格式·0 条，列表显示「这个压缩包是空的」提示行 |
| M21 | 图标 alpha 压黑 | `make_icons.py` 把 RGBA 合成到暖白底 `(247,244,238)`；实测 Icon 角像素 `(247,244,238)`；补 20@2x/20@3x/29@3x/40@3x |
| M22 | UIFileSharing 暴露崩溃日志 | 去掉 `UIFileSharingEnabled`；崩溃日志改到 `Library/Application Support/FuckCompress/` |
| M23 | FKCrash 其它 | 见 C1（ucontext/sigaltstack/panic hook） |
| M24 | 写目标目录非原子/失败不告知/导出失败误报取消 | 解压失败文案在已写入部分文件时追加「出错前已写入的部分文件保留在目标文件夹」；导出框失败（present 超时）单独提示「没能打开系统保存框，请重试」并复位；iCloud `NSFileCoordinator` 未做（文档记为限制） |
| M25 | 选择器过宽/路径展示不一致 | `UTTypeData`（文件选择器不再能选文件夹）；`onOpenedJSON` 归一化显示路径（`\`→`/`、去 `./`），保留 `raw` 供 core 调用；非搜索子行显示所在目录而非「根目录」 |
| M26 | 文档/脚本漂移 | 本文件 + `docs/ios.md` 更新；`build-ios.sh` 路径可覆盖、BUILDNO 默认 4；`build_ipa.sh` rm -rf 前校验；`ios-ipa/tools` 非 git 仓，改动只在磁盘（已在文档注明） |

## 其它顺手修的 L

- `fuck_free_bytes` 改为 8 字节长度前缀，忽略调用方传入的 len（防 allocator 损坏）。
- `fuck_preview` 注释/语义写清（空条目 NULL+len0+无错；max_bytes<=0 → 0 字节；missing → `entry not found`）。
- `FKSanitize`：处理 DEL/C1 控制符，UTF-8 超过 240 字节按字符边界截断。
- 关于页显示 `v0.4.0 (build 4)`；帮助文案更新测试归档说明。
- `application:openURL:options:` + 启动 URL 支持「用 Fuck压缩 打开」（FKOpenURLNotification → 浏览页打开）。
- 菜单/芯片/排序按钮 busy 禁用；⋮ 加 accessibilityLabel。
- tar 读取不再把整包复制进 `TarItem.data`（`parse_tar_index` + 区间读）；`collect_inputs` 顶层大小写重名逻辑未动。

## 未做 / 残留

- 真机验证（必须由用户重签安装）：先验选择器是否可选，再验 build 2 的闪退点；崩了看启动弹窗并「复制报告」发回。
- `catch_unwind` 在 release `panic = "abort"` 下无意义，未加（改为 panic hook 落盘）。
- iCloud Drive / File Provider 的 `NSFileCoordinator` 协调未做。
- 压缩核心仍全量读入内存（线程/预算/UI 预检已缓解，未做流式输入）。
- tar.gz 仍整体解压入内存（gzip 不可 seek；iOS 上限 256 MiB）。
- Dynamic Type 下按钮固定高度可能轻微裁切（未真机实测）。
- 桌面/Android 端未重建发布包（只重建了 Windows 桌面 exe 用于回归脚本）；core 改动对桌面/Android 行为的影响：zip/tar 按需读盘、大小写碰撞在 macOS/iOS 生效、Windows 不变。
