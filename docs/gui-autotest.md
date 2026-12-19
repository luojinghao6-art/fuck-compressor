# Fuck压缩 GUI 无打扰自动化驱动协议（FUCK_GUI_CTL）

目的：让测试脚本/agent 在**不抢焦点、不移动鼠标、不截屏桌面**的情况下驱动 `fuck-gui.exe` 并拿到截图与状态。多实例可并行（各用各的控制目录）。

## 用法
```powershell
$env:FUCK_GUI_CTL = 'D:\path\ctl'      # 任意空目录；GUI 启动时不激活窗口（ViewportBuilder::with_active(false)）
Start-Process 'D:\claude\fuck\target\release\fuck-gui.exe'
# 然后往 ctl\cmd.txt 追加命令行；结果写到 ctl\log.txt，截图存到 ctl\<name>.png
Add-Content ctl\cmd.txt 'open|D:/path/a.fuck'
Add-Content ctl\cmd.txt 'select|1'
Add-Content ctl\cmd.txt 'screenshot|shot1.png'
```

- 轮询间隔 50ms；`cmd.txt` 里每行一条命令，`#` 开头为注释；参数用 `|` 分隔。
- 每执行一条命令，`log.txt` 追加 `CMD <命令>` 与一行 `STATE ...` 状态快照；截图完成追加 `SHOT <路径>`（或 `SHOT_ERR`）。
- 截图由 GUI 自己通过 `ViewportCommand::Screenshot` 读取自己的帧缓冲并保存 PNG（物理像素，含 DPI 缩放），不依赖窗口在屏幕前台，不会被遮挡/抢焦点。
- 状态行格式：`STATE archive=<名|-> rows=<n> selected=<Some(i)|None> modal=<none|pick|compress|password|message(..)|info> preview=<empty|loading|text(编码,字符数,字节数[,truncated])|hex(显示/总)|image(WxH)|dir(n)|toobig(n)|note(..)|error(..)> running=<true|false> status=<状态栏文本>`

## 命令一览
| 命令 | 作用 |
|---|---|
| `open|<archive>` | 打开压缩包（加密包会进入 password 模态） |
| `select|<row_index>` | 选中第 row 行并触发预览 |
| `add|<path1>|<path2>...` | 打开「新建压缩包」对话框（等价于选好输入后） |
| `fmt|<0|1|2>` | 对话框中切换格式 .fuck / zip / tar.gz |
| `strat|<0|1|2|3>` | 切换压缩方式 均衡(FCM-Lite，默认) / 极限(FCM) / 快(LZC) / 不压缩 |
| `out|<path>` | 设置输出路径 |
| `pw|on` / `pw|off` / `pw|set|<pw>|<pw2>` | 加密开关 / 设置密码及确认 |
| `go` | 点「开始压缩」（含空路径/空密码/两次不一致校验） |
| `type|<text>` | 给当前密码框填入文本 |
| `submit` | 提交密码框（等价确定） |
| `extract|<dest>` | 把当前归档解压到 dest（加密包且无会话密码时进 password 模态） |
| `extract-here` | 解压到 <包所在目录>/<包名>/ |
| `test` | 测试当前归档（全量解压到临时目录校验） |
| `refresh` | 刷新当前归档列表 |
| `report` | 打开压缩报告模态框 |
| `clear` | 清空当前列表 |
| `cancel` | 关闭任何模态框 |
| `resize|<w>|<h>` | 改变窗口内尺寸（逻辑像素） |
| `screenshot|<file.png>` | 保存自身帧缓冲截图（相对 ctl 目录或绝对路径） |
| `state` | 仅输出状态行 |
| `quit` | 退出程序 |

## 注意
- 异步任务（打开/压缩/解压/测试/预览加载）需要等下一条命令或 sleep 后再 `state`/`screenshot`；`STATE` 里的 `running=true`、`preview=loading` 表示还在跑（该字段输出的是 `true`/`false`）。
- 每次启动会 `READY`；进程退出后日志文件保留。
- 日志/截图目录由测试者自管；不要用桌面级 mouse_event / SetForegroundWindow 方式驱动 GUI（会抢用户窗口焦点）。

## 约束与健壮性（H 轮后）
- `cmd.txt` 必须无 BOM 的 UTF-8、以 `\n` 结尾追加；驱动现按字节偏移增量读取：文件被截断/重写会自动归零重读，只有以换行结尾的完整行才会执行，半行不会提前执行。
- 参数以 `|` 分隔，参数本身不能含 `|`；`type|` 仅作用于密码框；空文本可用 `type|`（空）提交会提示"请输入密码"。
- 任务进行中（`running=true`）再发 `go`/`extract`/`extract-here`/`test`/`open-default`/`open-as`/`saveas` 会得到 `ERR busy`；目标文件已存在时首次 `go` 返回 `ERR 目标文件已存在…`（confirm_overwrite 置位），再次 `go` 才会覆盖。
- 新增行为：`fmt|n` 切换格式会联动输出后缀并把非 .fuck 的 use_pw 置 off；`open|加密包` 后 `type|密码` + `submit` 可直接打开；错密码会在密码框内联报错并可再次 `type`/`submit` 重试（旧归档保留）。

## 追加命令（用系统程序打开 / 另存为）
| 命令 | 作用 |
|---|---|
| `open-default[|行号]` | 把选中（或指定）文件提取到 `%TEMP%\fuck-open\<包名>\<相对路径>` 并（非自动模式下）用默认程序打开；STATE 的 `opened=` 给出提取路径。自动模式下不实际启动外部程序 |
| `open-as[|行号]` | 同上但走「打开方式」对话框（自动模式下只提取） |
| `saveas|<dest>[|行号]` | 把选中（或指定）文件另存到 dest；STATE `opened=` 变为目标路径 |

## 追加命令（文件夹式浏览）
| 命令 | 作用 |
|---|---|
| `cd|<相对路径>` 或 `cd|` | 进入归档内目录（空=根）；不存在返回 ERR |
| `up` | 返回上一级；已在根返回 ERR |
| `enter` | 等价按 Enter：选中文件夹则进入，选中文件则用默认程序打开（自动模式下只提取） |

STATE 增加 `cwd=<相对路径或 />`（当前所在目录）。

## 性能相关补充
- `STATE` 增加 `progress=<已处理原始字节>/<总原始字节>`（压缩任务进行中会递增；空闲/完成后为 0/0）。
- 打开压缩包后会在后台创建惰性 `ArchiveReader`（只读头/索引/段表，不整包解码）；创建完成前 `select` 会显示 `preview=loading`（或旧预览状态），`TaskOut::Reader` 到达后会用当前选中项重新触发预览；之后 `select` 走懒解码（文本/hex 只解前 256 KiB 前缀，图片全量），已解前缀/整段缓存在 reader 里，同一段再选秒开。自动驱动下 `screenshot` 若窗口被最小化/尺寸为 0 会记 `SHOT_ERR … skipped` 而不是发截图（避免 eframe 0×0 缓冲崩溃）。
