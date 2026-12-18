# Fuck压缩 Windows GUI（模板 B · 经典工具栏）

代码：`crates/fuck-gui/`（Rust + eframe/egui 0.32 + rfd 0.15，GL 渲染）。
产物：`target/release/fuck-gui.exe`（约 4.7MB，仅系统 DLL + OpenGL）。

## 界面（按模板 B 实现）
- 蓝色标题条（logo + “Fuck压缩 — <压缩包名>” + 版本）
- 菜单行：文件（打开压缩包/添加压缩/退出）· 压缩（开始压缩/解压到/测试）· 查看（刷新/压缩报告/清空）· 工具 · 帮助
- 工具栏：添加压缩（主按钮）/ 解压到… / 查看 / 清空 / 压缩报告 / 测试（自绘图标）
- 位置栏：`此电脑 › <文件名>` 药丸 + 文件/文件夹计数
- 文件表：名称 | 原始大小 | 压缩后 | 节省 | 类型 | 修改时间（zip 显示每文件压缩后与节省；.fuck 固实流只有整包比例，单文件列显示 —）
- 状态栏：进度条（压缩/解压时蓝色跑马灯 + 已用时）+ 状态文本（打开/完成后的 原始→压缩后·节省%·用时）+ 版本
- 空状态：拖拽提示 + 添加压缩/打开压缩包按钮；支持把文件/文件夹直接拖进窗口

## 功能
- 打开/查看：.fuck / .zip / .tar / .tar.gz（自动识别；加密 .fuck 弹密码框；`fuck-gui.exe <archive>` 启动参数直接打开）
- 压缩：「添加压缩」弹选择框（文件可多选 / 文件夹可多选），菜单也单独提供「添加文件…」「添加文件夹…」，拖拽同样支持 → 对话框选格式（.fuck/zip/tar.gz）、方式（标准/快/不压缩）、输出路径、密码（仅 .fuck，二次确认）→ 后台线程运行，UI 不卡
- 解压到…：选目标文件夹；加密包弹密码框
- 测试：解压到临时目录做全量 CRC32+SHA-256 校验后清理
- 压缩报告：格式/版本/加密/编码/文件数/原始/压缩后/节省%
- 字体：启动时加载系统 CJK 字体（Deng.ttf → msyh.ttc → simhei.ttf → simsun.ttc → NotoSansSC-VF）
- 后台任务全部通过 mpsc 回传结果，不阻塞事件循环

## 构建
```
RUSTUP_HOME=D:/rustup CARGO_HOME=D:/cargo cargo +stable-x86_64-pc-windows-gnu build --release -p fuck-gui
```

## 自动化驱动（测试用）
设置环境变量 `FUCK_GUI_CTL=<控制目录>` 后启动，GUI 不激活窗口、不抢焦点；通过 `<ctl>/cmd.txt` 追加命令（open/select/add/go/extract/test/resize/screenshot/state/quit 等），结果写 `<ctl>/log.txt`，截图由 GUI 自身帧缓冲保存 PNG。完整协议见 `docs/gui-autotest.md`。
