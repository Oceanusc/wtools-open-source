# WTools

WTools 是 Windows x64 桌面启动器与 Web 插件宿主。它可以用名称、拼音或首字母查找应用和系统设置，通过 Everything 搜索本地文件，还提供剪贴板历史、超级面板和独立的 Web 插件窗口。

当前源码版本为 **0.8.13**。界面使用 Vue 3 和 Vite，宿主使用 Rust、Tauri 2 和 Microsoft Edge WebView2。

使用问题和功能建议可提交到 [GitHub Issues](https://github.com/Oceanusc/wtools-open-source/issues)。

## 下载与快速开始

1. 在 Windows x64 上安装 Microsoft Edge WebView2 Runtime，并从发布页下载便携 ZIP（`WTools-Everything-windows-x64.zip`）或 NSIS 安装包。若发布页暂无安装包，可按下文[从源码构建](#从源码构建)。[GitHub Releases](https://github.com/Oceanusc/wtools-open-source/releases)
2. 使用便携版时，完整解压后运行 `wtools.exe`。安装版选择「所有用户」并授权后，若系统没有 Everything 服务，安装程序会一并安装该服务以加快 NTFS 整盘索引。「仅当前用户」和便携版只复用已有服务。
3. 按 **Alt+Space** 呼出启动器。默认组合键被占用时，WTools 会依次尝试 **Ctrl+Alt+Space** 和 **Ctrl+Alt+J**，也可以左键单击系统托盘图标。
4. 输入名称或关键词，用方向键选择结果，按 **Enter** 打开。点击搜索框右上角的图标进入「设置中心」。切换到其他应用时，启动器会自动收起。再次呼出时，可继续停留在原页面，也可在「通用设置 → 行为」设置隐藏多久后自动返回搜索。

## 常用操作

| 功能 | 操作方式 |
| --- | --- |
| 搜索与启动 | 输入「记事本」、`jishiben` 或 `jsb`，或搜索「夜间模式」「锁屏」等 Windows 入口。输入 `=2*(3+4)` 后按 Enter 可复制计算结果。搜索尚未完成时按 Enter，会等待本次结果并执行一次。继续输入、切换页面或收起启动器会取消等待。 |
| 自定义命令 | 在「设置中心 → 本地启动」添加文件、目录、程序或 HTTP(S) 网址。在「所有指令」管理别名、启停状态和快捷键。 |
| 本地文件搜索 | 搜索「本地搜索」打开独立窗口，按盘符或文件类型筛选、排序和预览。文件预览失败或超时后，可点击「重试预览」。WTools 优先连接正在运行的 Everything，其次后台启动已安装版，找不到时使用内置版。内置版在服务运行时默认索引固定 NTFS 磁盘，无服务时默认扫描桌面、下载、文档等常用目录。圆环按已完成的步骤显示流程百分比，下方显示等待时间，索引就绪后自动搜索。连续约 90 秒无法读取引擎状态时会提示重试。滚动时缓存最近的 10 页，分页超时可在窗口底部重试。查询期间引擎退出会尝试重连，内置版短时间内反复退出会停止自动重试。按 Ctrl+L 选中搜索词，↓ 进入结果，Page Up / Page Down 翻页，Home / End 跳到当前缓存首尾，Enter 打开，Ctrl+Enter 定位文件，Esc 返回搜索框。 |
| 剪贴板 | 在启动器按 **Ctrl+V** 粘贴文本、图片或文件，查看相应操作。搜索「剪贴板」可打开历史，按类型筛选、收藏、复制或粘贴回原窗口。图片靠近可视区域时加载缩略图，长文本和文件列表可点击「展开」查看更多内容。 |
| 超级面板 | 在「通用设置 → 超级面板」开启鼠标触发。未启用鼠标触发时，首次打开面板才会创建窗口。面板显示固定项，也会根据剪贴板和前台窗口提供可用操作。隐藏后会释放面板持有的剪贴板内容、窗口信息和结果列表。 |
| 唤醒方式 | 在「通用设置」修改呼出快捷键，支持组合键和双击修饰键。在「唤醒与托盘」设置悬浮球、全屏热键和唤醒黑名单。关闭悬浮球后，下次启动时不创建它的窗口。右键悬浮球可打开设置、隐藏悬浮球、重启或退出。 |
| 本地 HTTP 服务 | 在「设置中心 → HTTP 服务」启用回环地址上的状态接口。配置 Token 后，请求需携带 `Authorization: Bearer <Token>`。可另行开启「提供插件 MCP 工具」，通过 `/mcp` 供本机 AI 客户端调用；MCP 必须设置 Token，默认关闭。修改配置会重新启动监听器，端口占用时显示错误。 |

启动器优先恢复已校验的快捷方式和缓存的 Windows 应用列表，后台再核对安装包和全部目录。目录变化时只检查受影响的根目录，复用未变化文件的名称、拼音和去重信息。系统操作和自定义命令从当前配置读取。中文输入法组词时不执行命令，索引刷新后会尽量保留原选中项。缓存读取失败时自动重新解析。如果软件更新后名称或图标仍未刷新，可搜索并执行「刷新应用索引」强制重新解析。图标读取失败后，30 秒后再次请求时会重试。

超级面板和悬浮球隐藏时会在支持的 WebView2 版本上请求降低内存使用目标，再次显示时恢复。插件后台任务不受此设置影响。

「定时任务」在 WTools 运行期间按本机时间执行五字段 Cron，支持数字、`*`、范围、逗号和步长，星期 `0` 或 `7` 为周日。目标填写完整的指令名、自定义别名或「所有指令」中的指令 ID。新增或更改启用任务的目标时，会精确匹配并绑定唯一的指令 ID。旧任务首次执行时尝试精确绑定。指令失效会报错，不会自动改用相似指令。取消系统确认时，任务显示「已取消」。每个任务在同一分钟至多触发一次，执行期间跳过重叠触发，关闭应用期间错过的时间点跳过。任务配置在保存时预解析；没有启用任务时等待配置通知，有任务时按分钟边界检查，避免每秒后台轮询。任务列表显示最近执行时间和结果，失败后等待下一次匹配时间。日期与星期同时指定时，任意一个匹配即可。[Cron 字段规则](https://man7.org/linux/man-pages/man5/crontab.5.html)

「权限管理」控制插件的剪贴板输入与写入、宿主文件接口、网络请求和系统操作与外链。请导入来源可信的插件。未为插件设置单独权限时，宿主默认允许这些能力。用户可在首次打开插件前调整权限。修改后按请求检查当前配置，撤销网络权限会取消插件在途的宿主网络请求。浏览器自身的本地存储和用户主动选择文件由 WebView 的浏览器机制管理。

更多键盘操作、Everything 索引设置和自定义命令示例见 [WTools 使用指南](docs/guide.md)。

「通用设置 → 行为」支持自动清空搜索框和自动返回搜索的等待时间。启用节省模式后，后台启动或隐藏主窗口达到指定时间会释放临时搜索结果和图标缓存，并在支持的 WebView2 版本上降低主窗口的内存使用目标，再次呼出时恢复正常模式。插件窗口不受此设置控制。

## 插件市场

- **安装与更新**。打开「设置中心 → 插件市场」，按分类或名称查找插件，查看兼容要求并安装。点击「刷新目录」获取线上版本。市场默认读取官方目录。[官方插件仓库](https://github.com/Oceanusc/wtools-plugins) · [官方目录 JSON](https://oceanusc.github.io/wtools-plugins/catalog.json)
- **批量重命名**。WTools 0.8.2 起可从市场安装。插件支持文件拖放与剪贴板导入，宿主会在原地改名之前确认批次。
- **试用与导入**。在「设置中心 → 已安装插件」点击「安装文本工坊示例」，回到启动器搜索「文本工坊」。也可点击「导入插件」，选择根目录含 `plugin.json` 和 HTML 入口的 ZIP、ZPX 或 ASAR 包。
- **开发与调试**。在「已安装插件」注册包含 `plugin.json` 的开发目录。修改文件或重新构建后，在插件详情点击「重载目录」并重新打开。文本工坊源码可直接注册。[仓库示例](examples/text-workbench/) · [WTools 插件 AI 开发指南](docs/wtools-plugin-ai-guide.md)
- **搜索栏推送**。对于声明推送功能的插件，可在已安装详情打开「搜索栏推送」，并在聚合模式查询。以文本工坊为例，输入「文本统计 你好」会显示「2 字符 · 1 行」。
- **自定义目录**。自行编译宿主时可用环境变量 `WTOOLS_PLUGIN_MARKET_URL` 指定 HTTPS 目录文件地址。GitHub Actions 可使用同名仓库变量。[目录格式](docs/guide.md#配置官方插件目录)

普通 Web 插件通过 `window.wtools` 使用公开 API，包括文件选择及授权目录读写、插件私有目录、PNG 图片剪贴板、当前窗口控制和包内子窗口。插件数据库由宿主持久化，自动导入旧存储，更新/删除文档通过 `_rev` 检查冲突。文件、子窗口、图片剪贴板及宿主持久化数据库要求 0.7.1 或更新版本。另有 `getFileIcon(path)` 读取本机图标、`shellShowItemInFolder(path)` 定位文件。[公开 API](docs/wtools-plugin-ai-guide.md#公开-api-参考) · [TypeScript 类型](types/wtools.d.ts)。备忘录、hosts 切换、ToDo 待办、进程与端口管理、网页快开、截图工具使用各自的原生接口，正式安装包由宿主验证官方签名。[原生接口与签名](docs/wtools-plugin-ai-guide.md#宿主隔离与官方原生接口)

插件可用 `onPluginReady` 完成异步初始化、用 `onPluginOut` 暂停后台工作，通过 `hasCapability` / `getCapabilities` 判断宿主能力及当前许可。子窗口提供就绪等待、消息排队、请求响应和关闭通知；`db.onChanged` 在文档/设置写盘后通知同一插件的窗口。新通用接口提供机器可读的错误码，数据库冲突仍作为返回值处理。

插件还可持久化动态功能入口、申请用户确认的后台定时任务、将文本/PNG 粘贴回原应用，以及发送可点击的 Windows 原生通知。`request(..., { stream: true })` 提供流式响应和下载进度，可处理 SSE 原始数据。定时任务仅在宿主运行期间执行；流式长连接最长 120 秒。[接口与限制](docs/wtools-plugin-ai-guide.md#公开-api-参考)

从 **0.8.13** 起，插件可用 `hasCapability("database.pagination")` 检测 `db.allDocs(filter, { offset, limit })` 分页支持。单次最多传入 4096 个 ID，响应上限为 16 MiB。超限时请分批读取。

从 **0.8.0** 起，公开协议扩展到 **1.3**：普通插件可查询显示器及 DPI、截图/框选/取色、复制和粘贴已授权文件、向原应用模拟 Unicode 输入、按插件名和功能 code 跳转，以及批量写入数据库。`db.sync()` 经用户确认后与已登录的私有服务手动同步文档和设置，冲突时由用户选择整库版本，附件及私有文件不包含在内。旧 EXE 需重新构建或使用配套版本，并用 `hasCapability` 检测新增能力。

`ai()` 可调用插件自行配置的兼容 OpenAI 服务，支持流式文本和 `registerTool` 工具调用，宿主不附带模型或 API Key。清单声明的工具还可通过可选的本地 MCP 服务对外提供，客户端地址为 `http://127.0.0.1:<端口>/mcp`（Streamable HTTP）；文本工坊示例提供 `count_text` 工具。Node/Electron 兼容层、uBrowser、内置 FFmpeg/Sharp 和支付接口仍未提供。[新增 API、MCP 和使用示例](docs/wtools-plugin-ai-guide.md#扩展公开接口协议-13)

**截图工具**需配套插件仓库的 `plugins/wtools-screenshot/`。注册开发目录后搜索「截图工具」进入编辑器，搜索「截图」立即框选，或搜索「延时截图」等待指定时间后框选。支持跨显示器选区、标注、美化、复制 PNG、保存 PNG、置顶贴图和本机图片盒子。框选时用 Enter 确认、Esc 或右键取消；未框选时按 Enter 使用整个虚拟桌面。截图和贴图受插件「系统操作」权限控制，图片读写剪贴板受「剪贴板」权限控制，原生保存受「文件」权限控制。旧版宿主仍可使用图片导入与美化；原生截图能力要求 0.7.1 或更新版本。

## 本机数据与升级

WTools 将数据保存在 **%LOCALAPPDATA%\WTools** 下。

| 路径 | 内容 |
| --- | --- |
| `state.json` | 设置、固定项和启动历史 |
| `state.backup.dat` | 当前 Windows 用户加密的最近有效配置备份，不含最近使用记录 |
| `shortcut-index-v2.dat` | 当前 Windows 用户加密的快捷方式及 Windows 应用索引缓存，包含路径、搜索字段及用于去重的启动信息 |
| `tools.json` | 自定义启动项 |
| `plugins/` | 插件安装记录和包快照 |
| `plugin-webviews/` | 按安装标识隔离的 WebView 存储 |
| `plugin-databases/` | 插件文档及键值数据库，保留旧 WebView 记录作为迁移备份 |
| `sync-plugin-db-<账号标识>-<插件标识>.json` | 按同步账号隔离的插件数据库同步基线摘要和远端版本 |
| `plugin-data/`、`plugin-temp/` | 插件私有文件及临时工作目录，当前不自动清空 |
| `everything/` | 内置 Everything 引擎、配置和索引 |

剪贴板历史按当前 Windows 用户加密保存在本机。启动时在后台按原顺序装载记录，小记录最多同时解密两条，大图片单独解密，校验后释放图片像素，预览、复制、粘贴或拖拽图片时再读取原图。宿主缩略图缓存上限为 4 MiB，主窗口休眠时会释放。WTools 通过 Windows 剪贴板通知接收变更，每 30 秒补查一次。注册通知失败时自动回退到每 500 毫秒检查一次。

卸载插件会移除安装记录和入口，插件的本机存储可在同标识插件重新安装后继续使用。

设置变更写盘成功后自动更新加密备份。若 `state.json` 损坏，启动器会暂停写入。在「设置中心 → 我的数据 → 恢复备份」确认后，程序保留损坏的 `state.corrupt-*.json` 原件并恢复配置。退出并重新启动 WTools 后快捷键和后台服务一同生效。备份使用 Windows DPAPI，只适用于原 Windows 用户。配置可能含服务凭据，分享日志时请勿附上数据目录。

插件数据库兼容旧版 JSON 快照。普通更新只追加带序号和 SHA-256 校验的增量记录，日志超过 1 MiB 前合并为新快照。同步和读取都会合并已提交的变更。升级后如需回退旧版本，请使用升级前备份，旧版本无法解析含增量记录的新文件。

「我的数据」按类别列出剪贴板、插件数据库和 WebView2 磁盘占用。运行中的插件还显示窗口数和 WebView2 进程私有内存估算值，点击「刷新统计」重新采样。隐藏的插件窗口降低内存目标，保留页面和后台任务。页面重载、窗口退出或网络权限撤销时取消相关请求。

插件窗口按插件标识隔离存储。WTools 请求 WebView2 将每个环境的 HTTP 磁盘缓存限制为 1 MB，并关闭 GPU 着色器磁盘缓存。实际效果取决于 WebView2 版本，1 MB 限制不包含运行组件和插件数据。

在「设置中心 → 我的数据 → 插件 WebView2 缓存」可查看并手动清理网页、代码、图形和组件下载缓存，包括已卸载插件留下的这几类缓存。运行中的插件和被占用的文件会跳过，关闭插件后可重试。清理保留登录状态、插件数据库、本地存储和已安装的 WebView2 组件。部分缓存会在下次使用时重新生成。

启动时如果剪贴板索引、历史记录或保留天数配置读取异常，或索引为空但仍有未标记为待删除的历史文件，WTools 会暂停记录和清理，避免覆盖原文件。请在设置中查看剪贴板保留天数旁的错误提示，先备份 `%LOCALAPPDATA%\WTools\clipboard`，检查文件访问权限或从备份恢复异常文件后重启。清理只删除已加载且本次移除的记录，未收录在索引中的文件会保留。如果文件被占用，列表会先更新，启动器会提示仍有文件待清理。WTools 会在接下来的三次定时清理中重试，重启或再次更新历史时也会重试。后台写入失败时，启动器每分钟最多提示一次。

「设置中心 → 数据同步」可连接私有同步服务器。设置同步涵盖主题、搜索布局、紧凑顶部栏和固定项。启动器最多固定 80 项，单项目标上限为 2048 个 UTF-8 字节。旧固定项超限时，按同步提示的序号取消固定后再同步。处理冲突时，如果账号、本机设置或云端版本已变化，原先的确认会失效。若仍有冲突，需要重新选择保留的版本。插件二进制附件通过「同步插件附件」单独处理。[同步操作](docs/guide.md#本地插件与数据同步)

在「通用设置 → 软件更新」检查到新版后，点击「立即更新」。启动器和设置页会显示下载进度与校验状态。WTools 边下载边校验 SHA-256，校验通过后退出并启动更新。也可以用「查看下载」手动升级。

安装版由 NSIS 在原位置更新。便携版会保留旧 EXE，直到新版启动器完成首次搜索并通过短暂的启动检查。新版启动失败且进程已退出时，便携版会尝试恢复旧版。如果 45 秒内没有确认且新版无法正常关闭，更新程序会保留备份并提示路径。安装版不自动回滚安装目录。

手动升级便携版前，从托盘退出 WTools，再完整解压新版。如果此前使用了不同的数据目录，可先备份旧目录，并确认新版数据目录尚未创建，再迁移到 `%LOCALAPPDATA%\WTools`。EXE 路径变更后，可在新版的「通用设置 → 开机自启」重新登记启动路径。

## 从源码构建

准备 Windows x64、Microsoft Edge WebView2 Runtime、Visual Studio Build Tools 的「使用 C++ 的桌面开发」工作负载及 Windows SDK。工具链使用稳定版 Rust、Node.js 24 和 `package.json` 指定的 pnpm 11.10.0。

在 Visual Studio 的 Developer PowerShell 中进入仓库根目录，执行以下命令。

~~~powershell
rustup target add x86_64-pc-windows-msvc
pnpm install --frozen-lockfile
pnpm run build
cargo build --release --locked --target x86_64-pc-windows-msvc --manifest-path .\src-tauri\Cargo.toml
~~~

生成的 EXE 位于 `src-tauri\target\x86_64-pc-windows-msvc\release\wtools.exe`。内置 Everything 压缩包已嵌入 EXE。

在相同机器和负载下运行以下命令，可对比一万条模拟应用的目录搜索耗时（中位数和第 95 百分位，单位为微秒）。该基准不包含插件、窗口渲染或 IPC。

~~~powershell
cargo test --release --locked --target x86_64-pc-windows-msvc --manifest-path .\src-tauri\Cargo.toml benchmark_catalog_search -- --ignored --nocapture
~~~

运行 `powershell.exe -NoProfile -File ./scripts/test-portable-update.ps1`，可在临时目录使用模拟程序验证便携更新成功和启动失败回滚，无需下载或替换实际安装的 WTools。

退出 WTools 后用 PowerShell 7 运行 `./scripts/measure-launcher.ps1`，可测量发布版后台启动到首次搜索完成的时间、主进程 CPU 占用（以单核为 100%）以及主进程和 WebView2 子进程的专用内存。脚本使用当前用户配置，默认预热 3 秒、采样 5 秒，完成后保留应用运行。可用 `-SampleSeconds 30` 延长采样，或用 `-Exe` 指定其他构建的路径。已有实例时，运行 `./scripts/measure-launcher.ps1 -ProcessId (Get-Process wtools).Id -SampleSeconds 30 -Count 10` 可连续采样 10 次，记录宿主和 WebView2 的 CPU 占用、专用内存及其变化，不重启应用，首次搜索耗时留空。采样结果还包括工作集总和、句柄数及变化、每秒写入的 I/O 数据量。工作集可能重复计算共享内存，写入量包含非磁盘 I/O，采样间隔内已退出的进程可能漏计。

可在 Windows 交互会话中独立运行以下命令，使用临时数据目录和隐藏的真实 WebView2 窗口循环加载文本工坊并触发搜索。测试不注册全局快捷键、剪贴板监听或后台任务。临时配置保存在 `%TEMP%` 下的 `wtools-smoke-*` 目录。通过环境变量 `WTOOLS_SMOKE_SECONDS` 指定持续秒数，默认 15 秒。

```powershell
cargo test --release --locked --target x86_64-pc-windows-msvc --manifest-path .\src-tauri\Cargo.toml isolated_webview_smoke -- --ignored --nocapture
```

在当前桌面没有运行 Everything 客户端时，可单独验证内置引擎退出后的自动恢复和重试限制。此用例使用独立的临时目录及测试文件，检测到已有桌面实例时会拒绝运行。

```powershell
cargo test --release --locked --target x86_64-pc-windows-msvc --manifest-path .\src-tauri\Cargo.toml isolated_engine_recovery -- --ignored --nocapture
```

打开「设置中心 → 调试日志」并启用日志，执行几次搜索后点击「刷新」。面板按启动器和剪贴板分别显示最近 256 次成功搜索中的耗时中位数、P95 和等待锁的 P95，单位为微秒。统计从宿主收到搜索命令开始，包含工作线程排队，不含前端渲染和响应传输。采样只保留类型和耗时，清空日志时同步清除。启用日志后还可查看每轮快捷方式检查的条数、复用条数和处理耗时。

| 任务 | 命令 |
| --- | --- |
| 前端类型检查 | `pnpm run typecheck` |
| 前端行为和设置保存回归测试 | `pnpm run test` |
| 检查 Tauri 命令注册和窗口授权 | `./scripts/check-tauri-commands.ps1`（PowerShell 7） |
| 生成 NSIS 安装包和便携 ZIP | `./scripts/package-windows.ps1`（PowerShell 7，需先安装依赖） |
| 从已有 release EXE 生成便携 ZIP | `./scripts/package-everything.ps1`（PowerShell 7） |

打包后的文件位于 `dist/`，包括 `WTools-<版本>-win-x64-setup.exe` 和 `WTools-Everything-windows-x64.zip`。打包脚本使用锁定的 Tauri CLI 版本构建前端和 release EXE。Tauri 在打包前从内置压缩包提取服务程序到 `src-tauri/target/everything-service/`，供 `src-tauri/everything-service.nsh` 使用。

Windows CI 在推送 `main` 或发起 Pull Request 后运行命令检查、前端类型检查与构建、Cargo 测试，再使用同一脚本打包。可在对应的 Actions 运行页面下载安装包、便携 ZIP 和 `WTools-Windows-x64` 主程序构建产物。[Windows CI](.github/workflows/windows.yml)

## 源码导航

各窗口的页面入口位于 `ui/windows/`。主启动器、悬浮球、超级面板、本地搜索和备忘提醒各有一个目录，存放各自的 HTML、启动脚本和页面专用样式。通用样式位于 `ui/shared/styles.css`。`vite.config.js` 声明构建入口，`src-tauri/tauri.conf.json` 指定窗口 URL，备忘提醒的 URL 由 Rust 创建窗口时指定。

前端启动器的搜索、窗口、剪贴板与行为逻辑位于 `ui/launcher/`，本地文件搜索的预览队列位于 `ui/local-search/`，设置状态和保存队列位于 `ui/settings/`。设置组件在 `ui/components/settings/` 下按 `general/`、`commands/`、`services/`、`plugins/` 和 `common/` 分组。Rust 设置模块分别由 `settings/config.rs`、`integrations.rs`、`shortcuts.rs`、`data.rs`、`debug.rs` 和 `http_service.rs` 处理配置模型、集成配置、快捷键、后台统计、日志和 HTTP 服务。任务调度、Cron 解析和指令执行在 `settings/tasks/`，插件宿主权限检查在 `plugins/permissions.rs`。

前端通过 `ui/host/` 调用宿主，静态资源位于 `ui/assets/`，公共交互与主题代码位于 `ui/shared/`。插件注册表、搜索与快捷键、启停命令分别在 `plugins/registry.rs`、`plugins/search.rs` 和 `plugins/commands.rs`，由 `plugins/mod.rs` 声明和导出。主界面的指令处理和键盘交互在 `ui/launcher/useLauncherActions.js` 与 `createLauncherKeyboard.js`，设置状态由 `ui/settings/useLauncherSettings.js` 按外观、通用、启动、剪贴板和更新分组。设置与指令管理 IPC 契约集中在 `ui/host/settings.ts` 和 `commands.ts`，设置菜单与搜索栏信息统一在 `ui/components/settings/views.js`。插件索引修改统一通过 `Registry::update` 先写盘再更新内存。

Rust 宿主源码按职责组织，`src-tauri/src/` 根目录只保留 `main.rs`，各子目录通过 `mod.rs` 声明实际模块：

| 目录 | 职责 |
| --- | --- |
| `app/` | 应用会话、系统托盘、开机启动和版本检查 |
| `launcher/` | 应用目录、指令管理、启动器搜索、执行、菜单和主窗口 |
| `clipboard/` | 剪贴板历史、交互命令和数据传输 |
| `input/` | 全局快捷键、双击修饰键和唤醒设置 |
| `search/` | 本地文件搜索和 Everything 集成 |
| `settings/` | 偏好设置、外观、通用设置和设置模块 |
| `desktop/` | 悬浮球和超级面板 |
| `platform/` | Windows Shell、前台窗口、选择文本、图标和系统设置 |
| `plugins/` | Web 插件清单、运行时、市场和宿主接口 |
| `sync/` | 账号、同步协议、自动同步和附件同步 |

默认工具、Windows 设置列表和内置 Everything 压缩包保存在 `src-tauri/resources/`，第三方许可保存在 `licenses/`。

| 模块 | 入口 |
| --- | --- |
| 应用与宿主 | [窗口入口](ui/windows/) · [主启动器 App.vue](ui/windows/main/App.vue) · [src-tauri/src/main.rs](src-tauri/src/main.rs) |
| 启动器搜索 | [ui/launcher/useLauncherSearch.js](ui/launcher/useLauncherSearch.js) · [search.rs](src-tauri/src/launcher/search.rs) |
| 本地文件搜索 | [LocalSearch.vue](ui/components/LocalSearch.vue) · [local.rs](src-tauri/src/search/local.rs) · [everything.rs](src-tauri/src/search/everything.rs) |
| 设置中心和插件管理 | [LauncherSettingsCenter.vue](ui/components/settings/LauncherSettingsCenter.vue) · [插件管理组件](ui/components/settings/plugins/) |
| 插件清单、窗口和 API | [manifest.rs](src-tauri/src/plugins/manifest.rs) · [runtime.rs](src-tauri/src/plugins/runtime.rs) · [protocol.rs](src-tauri/src/plugins/runtime/protocol.rs) · [bridge.js](src-tauri/src/plugins/bridge.js) |
| 开发约定 | [AGENTS.md](AGENTS.md) |

## 开源许可

WTools 原创代码采用 MIT 许可证。第三方代码和资源沿用各自的许可，应用内可在「通用设置 → 开源许可证」查看。

| 内容 | 许可与来源 |
| --- | --- |
| WTools 原创代码 | [WTools MIT](LICENSE) |
| 内置 Everything 1.4.1.1032 x64（含 PCRE 声明） | [随附许可](licenses/Everything-LICENSE.txt) · [voidtools 下载与 SHA-256](https://www.voidtools.com/downloads/) |
| 来自 ZTools 的界面、图标和 Windows 设置数据 | [随附 MIT 许可](licenses/ZTools-MIT.txt) · [上游版本 `a4d0459`](https://github.com/ZToolsCenter/ZTools/tree/a4d0459) |
| 来自 ZTools 的移植插件代码 | [随附 MIT 许可](licenses/ZTools-plugins-MIT.txt) · [上游插件仓库](https://github.com/ZToolsCenter/ZTools-plugins) · [WTools 插件仓库](https://github.com/Oceanusc/wtools-plugins) |
