# Fuck压缩 · iOS 版

与 Windows / Linux / Android 同一套压缩引擎（`D:\claude\fuck\crates\fuck-core`），通过 `crates\fuck-ios`（C ABI staticlib）接入。
纯 Objective-C + UIKit 纯代码（无 Storyboard / Swift / 第三方库），min iOS 15.0，仅 iPhone 竖屏，bundle id `com.fuck.compressor`。

## 产物

- `dist/FuckCompressor.ipa`（副本 `dist/FuckCompressor-0.4.0-arm64.ipa`），build 4：554,197 B，arm64，未签名，sha256 `2ac97bb23d7c80a9e735f1cbf099a0105ea9840ace7831470817c8f639ab001c`。
- 用 Sideloadly / AltStore / Sidewinder 拖进来自动重签（免费 Apple ID 7 天过期）；bundle id 被占用就改成自己的。
- 装好后：设置 → 通用 → VPN与设备管理 → 信任开发者；iOS 16+ 需开开发者模式。

## 功能

- **压缩页**：添加文件（多选）/ 添加文件夹 / 清空；格式 `.fuck 自研` / `.zip` / `.tar.gz`；方式 `均衡·推荐`(FCM-Lite) / `极限`(FCM) / `快一点`(LZC) / `不压缩`(store)；密码（可选，仅 .fuck）；进度条 + 百分比 + 速度 + 预计剩余秒数；完成后系统导出框保存；压缩报告。
- **浏览 · 解压页**：打开压缩包（自动嗅探 .fuck/.zip/.tar/.tar.gz，加密包密码重试）；最近打开（书签）；包内文件夹逐级浏览 + `..（上一级）`；搜索；排序（名称/大小/类型）；文本 / 图片 / 十六进制预览（长按可另存单条目 ≤64 MB）；测试归档（CRC32+SHA-256，可取消）；解压全部到所选文件夹（进度 + 取消）。
- 顶栏 `⋮`：压缩报告 / 关于 / 使用帮助。全程不联网、不申请权限。

## 构建

```bash
bash scripts/build-ios.sh
```
依赖：同仓库 `crates/fuck-ios`、`D:/claude/ios-ipa` 的 Zig 0.17.1 + iPhoneOS 16.5 SDK 工具链、rustup 的 `aarch64-apple-ios` std。
`tools/patch_ar.py` 把 rustc 静态库成员的 iOS 平台命令改成 macOS 以便 Zig 链接器链接（最后再改回 iOS）。

## build 4 变更（2026-12-20）

- Info.plist：`CFBundleDocumentTypes` 补必填 `CFBundleTypeRole=Editor`；去掉 `UIFileSharingEnabled`；`UIUserInterfaceStyle=Light`。
- 崩溃日志改到 `Library/Application Support/FuckCompress/fk_last_crash.txt`（追加写，不再被 SIGABRT handler 截断；含 Rust panic、信号地址与 pc/lr/sp），下次启动弹窗可「复制报告」。
- 所有弹窗走 `presentModal` 排队（修复导出/密码/预览弹窗被 UIKit 丢弃后界面卡死）；busy 时禁用 ⋮。
- zip/tar 按需读盘与前缀预览；`.fuck` 解码缓存 48 MiB 上限；线程上限与 iOS 内存预算；压缩/解压前空间与体积检查；后台任务保活 + 不自动锁屏。
- 预览/另存大条目有进度、可取消；图片 >16 MP 降级十六进制；错误弹窗统一中文；测试归档按格式如实标注。
- 键盘遮挡、深色模式混搭、Dynamic Type、底部安全区、空归档提示、图标透明角压黑、同名文件被丢弃、Caches 残留等修复。
- 完整清单：`../docs/round8-ios-fixes-2026-12-20.md`；QA 报告 `../docs/qa-report-round8-ios-2026-12-20.md`。

## 限制

本机无 iOS 运行时：只做了 `verify_ipa.py` 静态核对、源码编译与 host 上 Rust C ABI 测试，**未真机实跑**。
写入 iCloud Drive / 第三方 File Provider 未用 `NSFileCoordinator`；tar.gz 仍整体解压（iOS 上限 256 MiB）；压缩不可取消。
详见 `../docs/ios.md`。

## 许可

[PolyForm Noncommercial License 1.0.0](../LICENSE)：允许个人学习、研究、教学与非营利使用，**禁止任何商业用途**（商业授权另行联系）。Rust 引擎与桌面/Android 端在同仓库根目录。
