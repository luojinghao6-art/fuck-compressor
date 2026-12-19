# Fuck压缩 Android 版 第 7 轮 QA 报告（20 agent，2026-12-19）

测试对象：Android v0.4.0 首个版本（commit 0d7933f 之后工作树，APK `D:\claude\fuck-android\dist\Fuck压缩-Android-v0.4.0.apk`）。20 个 agent 并行，10 个动态（两台 Android 15 x86_64 模拟器 `emulator-5554/5556`，锁目录排队 + adb/uiautomator 驱动）、10 个静态；各 agent 完整报告在 `_qa/round7/aXX/`（已清理）。结论：**C 级 2 个（一个 UI 崩溃链、一个 OOM；外加 1 个 core 级加密大包 bug）+ 约 18 个 M 级**，全部修复后重新出包并复验。

## 一、Agent 结论一览

| ID | 方向 | 结论 |
|---|---|---|
| A01 | UI 压缩主路径（12 场景） | PASS 0 C/M：三格式×四策略、多选、空文件、中文名核对一致；L：`.tar.gz` 后缀变 `.tgz`、清空未禁用、取消文案残留、`省 -x%` 文案 |
| A02 | 添加文件夹树压缩 | 主路径通过（嵌套/空目录/深路径/emoji/长名/混合输入/去重）；M：保存框默认停在源文件夹内 → 自包含风险 |
| A03 | 加密/密码流程 | 主链路全过（含多块加密包、CLI 互通）；M（设计口径）：切 zip 清空并禁用密码框使「只支持 .fuck」toast 不可达；L：空密码后状态残留 |
| A04 | 浏览+预览 | 六类包/畸形包/图片多格式全过；M：UTF-16LE BOM 被判成二进制显示 hex；M：截断提示 note 未挂到 dialog 永不显示 |
| A05 | 解压到 SAF 文件夹 | 14 组包主链路全过（特殊字符名/空目录/同名自动改名/取消恢复）；L×3（取消残留绿字、空目录 0 文件文案、copyNodeToTree 未 sanitize） |
| A06 | UI/UX 健壮性 | 无 C/ANR；M：密码框明文显示（setSingleLine 冲掉掩码）；M：未开包时解压按钮禁用无置灰、toast 不可达；M：busy 主按钮无视觉变化、清空可点 |
| A07 | 跨平台互通 | 通过 0 C/M：Win/WSL 12 个归档 Android 全解（哈希一致），App 产 4 包宿主/CLI/python 全过 |
| A08 | 性能内存 | 性能好（6MB 均衡 4.4s/极限 13.3s、进度 4Hz、无 ANR）；M：`cache/arc` 永不清理累积 25MB；M：2MB 文本预览 4.38s PSS+44MB 残留 36.7MB；M：截断提示不显示 |
| A09 | Rust JNI 审查 | 无 C；M：preview 持 SESSION 锁 + onDestroy 主线程 nativeClose（ANR 风险/预览不置 busy）；M：同名缓存覆盖致三方不一致；M：回调 Java 异常未 clear；L×6（局部引用、调试导出等） |
| A10 | Kotlin 审查 | **C-1** Activity 销毁后 ui{} 弹窗 BadToken 崩溃+泄漏；**C-2** 图片预览无降采样/上限 OOM 崩溃；M：onDestroy 抢锁 ANR、同名覆盖不一致、catch(Exception) 漏 Error 致 busy 卡死；L×12 |
| A11 | APK/签名审查 | 无 C；M：**`.so` p_align=0x1000 未 16KB 对齐**；M：keystore+口令入库/明文；M：`_qa/` 未忽略；M：targetSdk 35 < Play 要求 36；L×5 |
| A12 | 宿主 core 语义对照 | M：密文损坏报 decrypt failed 被 App 当「密码错误」循环（正确密码也无解）；M：core `sanitize_path` Windows 规则误拒 Android 合法名（`A.txt`+`a.txt`/`aux.txt`/`a:b`） |
| A13 | 安全隐私审计 | 无 C（0 权限、路径穿越防护实测有效、原生库加固符号干净）；M：keystore 入库、`cache/arc` 明文副本累积、wrapper 无 sha256 |
| A14 | 文档/文案一致性 | 无 C；M×4：错误统一中文说法不实、tar.gz 无进度、大图 hex 文案写 32MB 实际 1KB、主 README「剩余是 Android/iOS/ARM64」过时 |
| A15 | 与桌面版功能差距 | 对照表；最大缺口：扁平列表（无包内文件夹浏览/排序/搜索）、无测试归档/解压进度/取消/ETA/About/报告/另存；截断提示与图片上限问题；给 3 项优先建议 |
| A16 | Android 兼容面 | 无 >26 API；**C-01** 16KB 页对齐（16KB 页新机 dlopen 失败，catch(Throwable) 吞错致 busy 卡死）；M：API 35 状态栏白图标压近白底（截图实测对比度 1.13:1）；M：navigationBarColor 白但无深色导航图标；L×8 |
| A17 | 畸形/恶意包 fuzz | 57 样本 + 19 解压 + 13 预览 + 2 压缩：无崩溃/ANR；路径穿越 all-or-nothing 拒绝；emoji/204 字符长名全链路正确；M：错误详情英文；L×4 |
| A18 | 构建回归 | PASS：脚本任意 cwd、幂等、干净构建 8s、.so 与 target 一致、宿主不编 android 包、测试 36+13、回归脚本全过；M：APK 不可逐字节复现、dist 入库会脏；L：环境变量未文档化 |
| A19 | 全新安装端到端 | 主链路全通（桌面手绘图标、冷启动 581ms、加密/预览/解压哈希一致、后台/横屏/覆盖安装）；**C-1** 40MB→20MB 加密大包打不开：`payload length overflow`（core decrypt_range 偏移混用，chunks_per>1 时越界）；L×5 |
| A20 | 发布台账 | 可发但有条件；M：`_qa/` 忽略、A18 并发重打 dist、keystore 入库、缺手机安装说明、主 README 标题/限制过时 |

## 二、C 级（全部已修）

### C-1 加密大包（密文 > 8 MiB）解密 `payload length overflow`（A19；core）
- 现象：40MB→20MB 的加密 `.fuck` 打不开，报 `fuck: payload length overflow`（CLI/桌面 GUI/Android 全受影响）。
- 根因：第 5 轮修 `decrypt_range` 时只改了切片起点，但函数内 `off = pos - first_byte` 仍按密文增量（含每块 16B tag）算明文偏移；单线程每线程 1 块（≤8 块密文）时恒 0 侥幸通过，>8 块（chunks_per≥2）后偏移超界。
- 修复：`decrypt_range` 单独维护 `off += plain_len`（密文 `pos += plain_len + 16`）。回归测试新增 `encrypted_large_multichunk_roundtrip`（9.5MB 随机 + Store 策略 + 密码 → 10 块、8 线程每线程 2 块）。

### C-2 图片预览 OOM / 像素炸弹（A10 C-2、A15、A16 L）
- 现象：`BitmapFactory.decodeByteArray` 全量、无尺寸上限、在主线程、OOM 是 Error 不被 `catch(Exception)` 捕获 → 进程崩。
- 修复：后台线程里 `inJustDecodeBounds` 先读尺寸，>40M 像素直接中文提示不加载；按 2 的幂 `inSampleSize` 降采样到最长边 ≤2048；`OutOfMemoryError` 捕获转成「图片太大，内存不足」提示。

### C-3 Activity 销毁后弹窗崩溃 / 泄漏（A10 C-1）
- 现象：后台线程完成后经 `ui{}` 弹 AlertDialog，Activity 已 finish → `BadTokenException` 崩溃 + 窗口泄漏。
- 修复：`ui{}` 检查 `isFinishing || isDestroyed`（入队前与主线程执行前各一次）；`onDestroy` 里把 `Native.nativeClose()` 与清 `cache/arc` 放到后台线程（不再主线程等 SESSION 锁 → 也消掉 A09/A10 的 ANR 风险）。

### C-4 `.so` 未按 16 KB 页对齐（A11 M①、A16 C-01）
- 现象：两 ABI `PT_LOAD p_align=0x1000`，Android 15+ 16KB 页设备（Pixel 8/9、Android 16 新机）dlopen 失败；启动被 `catch(Throwable)` 吞掉、首次使用才 `NoClassDefFoundError` 且 busy 卡死。
- 修复：`scripts/build-android.sh` 两个 android target 加 `CARGO_TARGET_*_RUSTFLAGS="-C link-arg=-Wl,-z,max-page-size=16384"`；`llvm-readelf -l` 复验 LOAD align `0x4000`；`catch (t: Throwable)` 覆盖所有后台线程（失败恢复 busy）。

## 三、M 级与修复

| 问题（来源） | 修复 |
|---|---|
| API 35 状态栏：statusBarColor 被忽略，白图标压近白底（A16 M-01） | `setOnApplyWindowInsetsListener`（SDK≥35）：header 蓝色垫到状态栏后（top inset 加到 header padding），root 底部加 nav inset；SDK<35 保留 statusBarColor/navBarColor 经典路径；截图复验蓝条+白图标 |
| navigationBarColor 白无深色图标（A16 M-02） | SDK≥30 `insetsController.setSystemBarsAppearance(APPEARANCE_LIGHT_NAVIGATION_BARS)`，26–29 用 SYSTEM_UI_FLAG_LIGHT_NAVIGATION_BAR（setContentView 之后调用，避免 DecorView NPE） |
| 密码框明文显示（A06 M1） | `setSingleLine()` 前/后顺序修正 + 显式 `PasswordTransformationMethod.getInstance()`（压缩页与密码对话框）；UI dump 验证 `••••••`/password=true |
| UTF-16LE BOM 文本判成二进制（A04 M1） | `previewEntry` 先识别 UTF-8/UTF-16 BOM → 走文本解码，不再经过 `isLikelyBinary` |
| 截断提示永不显示（A04 M2、A08、A07 L1） | `showTextDialog` 把提示拼进正文开头「【仅显示前 X / 共 Y】」；实测 606KB 文本显示「【仅显示前 256.0 KB / 共 606.4 KB】」 |
| 大图 hex 降级文案名不副实（A14 M3、A15） | 改为「十六进制预览前 {实际 dump 的 min(len,1KiB)}」 |
| 损坏加密包被当密码错误死循环（A12 M1） | 提示语区分：`decrypt failed` → 「密码错误，或压缩包已损坏（请重试，或换一个完好的文件）」；`wrong` → 「密码错误，请重试」 |
| core 路径校验误拒 Android 合法名（A12 M2） | `sanitize_path`/`validate_extract_paths` 的冒号/保留设备名/尾部点空格/大小写冲突规则 `#[cfg(windows)]`；POSIX 只拦绝对路径与 `..`；新增 `posix_legal_names_not_rejected` 测试（WSL 15 项全过） |
| 同名缓存覆盖导致 session/列表/磁盘不一致；`cache/arc` 累积（A10/A09/A08 M、A13 M2） | 每次打开前清空 `cache/arc` 旧文件再拷；打开失败 `resetArchiveState()` 清条目/会话/信息栏；`onDestroy` 后台清 cache/arc；实测只剩当前包 |
| 预览不置 busy/可重入（A09/A10） | `previewEntry` 期间 `setBusy(true)`，结束/异常/最终 `setBusy(false)`；按钮置灰 alpha 0.45 |
| `catch(Exception)` 漏 Error 致 busy 卡死（A10 M3、A16 C-01） | 所有后台线程 catch 改 `Throwable` 并恢复 busy |
| 回调里 Java 异常未清（A09 M③） | JNI 回调 `call_method` 失败后 `exception_clear()`；删无用导出 `nativeReadEntry` 与死字段 `Session.path` |
| 保存框默认停在源文件夹内 → 自包含（A02 M-1） | `ACTION_CREATE_DOCUMENT` 带 `EXTRA_INITIAL_URI` 指向 Download（实测保存框在 Download，产物落 `/storage/emulated/0/small.tar.gz` 而非源目录） |
| `.tar.gz` 默认文件名 `.tgz`（A01 L1） | pendingExt 改 `.tar.gz`（实测 `small.tar.gz`，内容合法） |
| 取消保存/解压后状态残留（A01 L3、A05 L1、A06） | 取消时状态栏改 muted 色并显示「已取消压缩/已取消解压」；空密码 → 「未输入密码」 |
| 压大显示「省 -241.8%」（A01 L4、A19 L） | 负数改显示「增大 X%」；`String.format` 统一 `Locale.US` |
| 密码框切格式被清空+禁用，限制 toast 不可达（A03 M） | 切非 .fuck 时保留密码仅禁用，点开始压缩走原 toast 分支（实测提示出现） |
| `均衡 · 推荐` 折出孤字（A01/A06 L1） | 标签改 `均衡·推荐`、12.5sp、紧凑 padding、maxLines=1 |
| 「清空」busy 可点（A01 L2、A06 M3） | 清空点击检查 busy 并 toast；busy 时按钮 alpha 置灰；未开包时「解压全部到…」置灰 |
| keystore/口令入库、`dist`+`_qa/` 卫生（A11/A13/A20 M） | `git rm --cached keystore dist`；口令移入 gitignore 的 `keystore.properties`（build.gradle.kts 读取并缺文件报错）；`.gitignore` 重写（删重复 `_tmp/`、加 `_qa/ dist/ keystore/ keystore.properties`）；删重复 wrapper 文件；wrapper 加 `distributionSha256Sum`；gradle.properties 去多余 useAndroidX |
| targetSdk 35 < Play 要求 36（A11 M④） | targetSdk = 36（compileSdk 37 不变） |
| 主 README 标题/限制过时、Android README 不实/缺安装说明（A14 M1/M4、A19 M1、A20 M⑤） | 主 README 标题加 Android、可移植性行更新；android README 补「在手机上安装（最终用户）」、纠正「错误统一中文」说法、明确 `.tar.gz` 无中间进度、更新已知限制（含 A15 差距清单） |

## 四、L 级（记录/未改）

- 错误详情多为 core 英文原文（中英混排，保留）；`.fuck` 的 codec 字段恒 "mixed"；列表适配器不复用 convertView、重复显示大小列；大文本 TextView 一次性布局（2MB 预览 4.4s/PSS 残留）；`onDestroy` 后后台线程仍跑完但不再触 UI；字号变化触发 Activity 重建丢状态；`%F` 多文件无（Android 无此入口）；横屏浏览列表仅 1 行；目录行不显示父路径；uiautomator 可 dump 到已输明文（密码掩码只对 UI 显示，无障碍 dump 仍可见——属无障碍行为，L）；`copyTreeChildren` query 返回 null 静默空包；无自适应图标；仅中文硬编码；无 `ACTION_VIEW/SEND`；Play 上架需要的隐私声明/数据安全表未做；依赖镜像 aliyun 优先/无依赖校验（gradle verification-metadata 未做）。
- A15 列出的功能差距（包内文件夹浏览/排序/搜索、测试归档、解压进度与取消、压缩 ETA、压缩报告、About、单条目另存、最近列表）列为后续版本计划，未在本轮实现。

## 五、修复后复验（2026-12-19 晚）

- 新 APK：`Fuck压缩-Android-v0.4.0.apk` 1,577,265 B，SHA-256 `46808cf8ba7e46632374bba848f4b4b1342f1f6448e25a08960e2c9371d64bc5`；两 `.so` LOAD align `0x4000`（arm64 801,776 B / x86_64 912,520 B）；`apksigner verify` OK（keystore 与之前同证书，可覆盖安装）。
- 模拟器复测：启动状态栏蓝底白图标；压缩页密码框 `••••••`；密码对话框掩码；保存框默认 Download + `small.tar.gz` → pull 后 `tar tzf` 正常；取消后「已取消压缩」；压大显示「增大 547.1%」；9.5MB 密文加密包打开（错密码「密码错误，请重试」→ 对密码 2 条）→ 预览文本 → 解压 2 文件 → 设备端 SHA-256 与原始一致；`mixed.fuck` 中 UTF-16LE BOM 显示为文本、606KB 文本首行「【仅显示前 256.0 KB / 共 606.4 KB】」；操作后 `cache/arc` 只剩当前包。
- 宿主：Windows `cargo test -p fuck-core --release` 36 + 14；WSL 36 + 15（含 POSIX 名字测试）；`regression_v2.py` 15/15、`cross_check.py` 37/37；Windows `fuck.exe`/`fuck-gui.exe` 与 Setup、WSL Linux 二进制/deb/tar.gz 均用新 core 重建。
