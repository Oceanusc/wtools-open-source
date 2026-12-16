# WTools 使用指南

[返回 README](../README.md)

## 启动器与快捷键

- **Alt+Space** 呼出或收起启动器，占用时依次尝试 **Ctrl+Alt+Space** 和 **Ctrl+Alt+J**。在「通用设置」可更改呼出快捷键、切换主题和搜索布局。
- 在「通用设置 → 开机自启」启用后，WTools 会在当前用户登录 Windows 时后台启动。移动或更换 EXE 路径后，从新位置打开 WTools 并启用此开关，即可更新启动路径。
- 「通用设置 → 软件更新」提供版本检查和下载页入口。升级前按 [README](../README.md) 处理数据目录和开机自启，再完整解压新 ZIP 并打开 `wtools.exe`。[GitHub Releases](https://github.com/Oceanusc/wtools-open-source/releases)
- 输入名称、拼音或首字母，用方向键选择，按 **Enter** 打开。用右键菜单或 **Ctrl+D** 固定条目，拖动调整顺序。按 **Esc** 清除搜索词或粘贴内容，也可收起窗口。按 **Alt+F4** 或从托盘菜单退出。
- 右键点击应用、系统设置、自定义命令或支持的插件指令可绑定全局快捷键。支持 **Ctrl+Ctrl**、**Shift+Shift**、**Alt+Alt** 和 **Win+Win**。在「设置中心 → 所有指令」可管理别名、启停状态和快捷键。
- 悬浮球默认在主屏右侧，单击呼出启动器，按住可拖动。「通用设置 → 唤醒」可关闭悬浮球、选择呼出屏幕和设置前台应用黑名单。黑名单填写 `.exe` 文件名，也可搜索「添加到唤醒黑名单」将上一个前台应用加入。
- 在资源管理器或桌面呼出后，「窗口命令」可复制当前目录路径或在该处打开终端。搜索「窗口信息」可查看上一个前台窗口的标题、进程和位置。输入 `=2*(3+4)` 并按 **Enter** 可复制计算结果。
- 可直接搜索「夜间模式」「音量合成器」等系统入口，也可搜索「锁屏」「截图并复制到剪贴板」等操作。

## 本地搜索与 Everything

搜索「本地搜索」，或从搜索框右上角的菜单打开。可搜索全部已索引磁盘或指定盘符，叠加文件类型筛选，并对结果进行排序、预览或打开。

WTools 先连接正在运行的 Everything，再从 Windows 注册表和常见安装目录查找已安装的 Everything 并在后台启动。独立版使用自己的索引、设置和托盘图标，关闭 WTools 不会让它退出。没有找到可用的独立版时，WTools 会离线解包内置版。

选择「所有用户」安装 WTools 时，安装程序会在管理员授权后检查 [Everything 服务](https://www.voidtools.com/support/everything/everything_service/)。仅在服务不存在时，才将服务程序安装到 `%ProgramFiles%\WTools Everything Service` 并注册启动。已有服务（包括已停用的服务）保持原状。卸载时会检查安装记录和服务程序路径，只注销由该安装版创建且仍指向其服务程序的服务。便携版和「仅当前用户」安装不会注册服务。

内置版在启动时根据服务状态选择索引模式，两种模式分别保存设置和数据库。

- 服务运行时，默认快速索引固定 NTFS 磁盘，配置和数据库保存在 `%LOCALAPPDATA%\WTools\everything\ntfs`。可在「索引设置 → 索引 → NTFS」调整磁盘范围。
- 服务不可用时，沿用 `%LOCALAPPDATA%\WTools\everything` 中的文件夹索引。首次使用默认扫描桌面、文档、下载、图片、音乐和视频目录。切换模式时不会自动迁移自定义目录，按需在「索引设置 → 索引 → 文件夹」中添加。

打开本地搜索窗口时，WTools 会立即连接或启动引擎。内置 Everything 不显示托盘图标。最小化窗口不会停止引擎。关闭窗口时，若数据库尚未就绪，WTools 会让内置引擎在后台继续运行，就绪后或满 30 分钟时请求保存索引并退出。期间重新打开窗口可继续使用同一进程。正常退出 WTools 会立即请求内置引擎保存并退出。已在运行的独立实例保留原来的托盘设置，不会随 WTools 退出。

- 圆环按已完成的步骤显示流程进度。启动引擎时显示 0%，准备索引时显示 33%，查询文件时显示 67%，查询完成后直接显示结果。Everything 1.4 未提供已扫描文件的百分比，因此建立索引期间进度会保持在 33%。引擎正常响应时，等待超过两分钟仍会自动检测，索引就绪后自动搜索。若连续约 90 秒无法读取引擎状态，检查 Everything 后点击「搜索」重试。「停止等待」只停止本次自动查询，随时可点击「搜索」重新查询。
- 滚动结果时保留相邻 10 页（每页最多 60 条），向回滚动时自动重新读取较早的页面。分页请求超过 15 秒可在窗口底部点击「重试」。
- 新增磁盘后，如果索引已加载但该盘还没有文件，WTools 会继续查询约两分钟。期间引擎状态变化不会重新计时。首次查询或检查磁盘索引超时时，WTools 会自动重试，连续三次超时后提示手动重试。
- 如果已经安装独立版 Everything，可在其「索引设置 → 常规」中启用 Everything 服务（需管理员授权），再到「索引 → NTFS」勾选对应磁盘。如果之前在「索引 → 文件夹」里添加了同一盘符根目录，切换后可移除该索引项，避免重复扫描。
- 无需整盘搜索时，可在「索引设置 → 索引 → 文件夹」中添加具体目录。内置引擎也支持按文件夹扫描整盘，文件较多时可能需要几分钟。使用外部 Everything 时，在该程序中管理索引。

## 剪贴板与超级面板

- **Ctrl+V** 可粘贴文本、文件或图片。可用操作包括 JSON 格式化、打开网址、复制路径和将图片另存为 PNG。
- 在目标应用中用全局快捷键呼出 WTools，搜索「剪贴板」或「剪切板」并回车。可以按类型筛选、搜索内容或收藏记录。历史按当前 Windows 用户加密保存在本机，最多 100 项、总计 64 MiB，默认保留 180 天，可在「通用设置」调整。
- 单击选中，按住 **Shift** 单击可选中一段记录。右键打开操作菜单，双击将该记录粘贴回原窗口。拖动选中的图像或文件，可一起交给支持接收拖拽的 Windows 应用。图像也会作为临时 PNG 文件提供给接受文件的应用，成功拖出后由 WTools 在约一小时后清理缓存。
- **↑ / ↓** 和 **Tab / Shift+Tab** 在记录间移动，**← / →** 切换类型。焦点在类型标签上时，**Tab / Shift+Tab** 也可切换类型。按 **空格** 切换当前记录的选中状态，按 **/** 聚焦搜索框，按任意字母或数字也可开始搜索。
- 按 **Enter** 粘贴所选记录，按 **Ctrl+C** 或 **Command+C** 复制，按 **Delete** 删除。在搜索框内可照常编辑搜索文字。多选文本按列表顺序换行拼接，图像纵向拼接，文件合并为一组。混合选择会同时提供各类 Windows 剪贴板格式，目标应用决定接收哪种格式。
- 在「通用设置 → 超级面板」开启鼠标触发，默认长按中键 500 毫秒。也可将中键、前进键或后退键设为按下即触发，此时面板会接管该按键的普通点击。前台应用黑名单可按 `.exe` 文件名保留原鼠标操作。
- 从搜索结果的右键菜单可将常用应用和插件固定到面板。面板也会按当前剪贴板或前台窗口展示可用操作。

## 自定义命令和本地数据

在「设置中心 → 本地启动」可新增、编辑、停用或移除命令。命令可指向本地绝对路径或 HTTP(S) 网址，可选择或拖入目标。也可直接编辑 `%LOCALAPPDATA%\WTools\tools.json`，保存后点击「刷新索引」。

~~~json
[
  {
    "name": "项目文件夹",
    "keywords": ["project", "xm"],
    "target": "D:\\Projects"
  }
]
~~~

固定项和应用历史写入 `%LOCALAPPDATA%\WTools\state.json`，插件安装记录和包存放于 `%LOCALAPPDATA%\WTools\plugins`。`state.json` 缺失时使用默认设置，`tools.json` 缺失时使用内置的自定义命令示例。

如果启动器提示无法读取 `state.json`，WTools 会保留原文件并暂停保存该文件中的设置。恢复文件内容或读取权限后，重启 WTools 即可重新读取。

## 本地插件与数据同步

新版的云端同步文档使用 WTools 命名。升级前可在旧版把所需的云端设置和附件下载到本机，迁移数据目录后再用新版上传。使用同一服务器的设备应统一升级。

- 从「设置中心 → 插件市场」可以按分类浏览或搜索插件，查看版本、作者和兼容要求。市场会显示「安装」「更新」「打开」或「管理」。点击「刷新目录」可重新获取线上目录。
- 从「设置中心 → 已安装插件」可以安装「文本工坊」示例、导入本地插件或管理已安装的插件。卸载会移除入口和安装包，保留插件的本机数据。旧版预装的四项工具可从市场重新安装，继续使用原有数据。[插件市场说明](../README.md#插件市场)
- 本地导入接受 ZIP、ZPX 和 ASAR，包根目录须包含 `plugin.json` 与 HTML 入口。插件在 WebView2 中运行，`preload` 使用浏览器 API。
- 从插件市场安装 **进程与端口管理** 后，搜索「进程管理」或 `kill` 按内存排序，搜索「端口占用」或 `netstat` 按端口数排序。可在「已安装插件」的详情中开启「搜索栏推送」，以便从启动器的聚合模式查询进程名、PID 或端口。输入 `:8080` 只匹配端口。重启使用原命令行参数和可执行文件所在目录。
- 「数据同步」可连接私有同步服务器。设置同步范围为主题、搜索布局、紧凑顶部栏和启动器固定项。开启后台自动同步后，WTools 约每分钟检查一次；遇到冲突时暂停，处理冲突后恢复。插件附件通过「同步插件附件」单独同步，可按冲突项选择保留本机或云端版本。

### 配置官方插件目录

WTools 默认读取官方插件目录。官方插件仓库管理插件产物和上架清单，GitHub Actions 将 `catalog.json` 和 ZIP 一起部署到 GitHub Pages。[插件仓库](https://github.com/Oceanusc/wtools-plugins) · [官方目录](https://oceanusc.github.io/wtools-plugins/catalog.json)

如需覆盖默认地址，可在本地编译前设置环境变量 `WTOOLS_PLUGIN_MARKET_URL`，或在 WTools 本体仓库的「Settings → Secrets and variables → Actions → Variables」添加同名变量。插件发布新版时保留 `plugin.json` 中的标识并提高版本，用户刷新市场目录后即可更新。四个使用原生接口的官方插件还需要宿主认可对应包内容。

用其他 HTTPS 服务托管时，把目录 JSON 和插件 ZIP 放在同一个可公开读取的目录下，确保地址直接返回文件。

- 目录根对象包含 `schemaVersion: 1` 和 `plugins` 数组，最多 256 项。每个插件标识只列出一个发布版本。
- 每项填写 `name`、`title`、`description`、`author`、`category`、`version`、`minWtoolsVersion`、`package`、`size` 和 `sha256`。可选的 `featured` 为布尔值，`publishedAt` 为 Unix 毫秒时间戳。最近更新按发布时间排序。
- `category` 可用 `text`、`productivity`、`system`、`network`、`development`、`media` 或 `other`。版本字段使用 SemVer，包内 `plugin.json` 的 `name` 和 `version` 须与目录一致。
- `package` 填写同目录下的 ZIP 文件名，可使用英文字母、数字、点、下划线和连字符。`size` 为字节数，最大 48 MiB。`sha256` 为小写十六进制 SHA-256，可用 PowerShell 的 `Get-FileHash -Algorithm SHA256` 取得摘要后转成小写。

## 开发 Web 插件

[WTools 插件 AI 开发指南](wtools-plugin-ai-guide.md)包含可直接运行的示例、打包流程和 Windows 验收方法。查找接口签名、参数和返回值可打开 [公开 API 参考](wtools-plugin-ai-guide.md#公开-api-参考)。

将浏览器可运行的 HTML、资源和 `plugin.json` 放在同一产物目录。使用 Vue、React 或 Vite 时先构建，再确认产物目录包含清单和 `main` 指向的页面。

1. 从「已安装插件 → 注册开发目录」选择产物目录。源码仓库中的 `examples/text-workbench/` 可直接注册。
2. 修改并重新构建后，在插件详情点「重载目录」，再重新打开插件。开发副本使用独立的 `dev/<name>` 标识和浏览器存储，移除注册会保留源目录和本地数据。
3. 打包时以产物目录的内容为包根。修改示例后作为新插件安装时，先改清单的 `name`，避免与内置版本冲突。例如从仓库根目录打包文本工坊：

~~~powershell
Compress-Archive -Path .\examples\text-workbench\* -DestinationPath .\my-text-workbench.zip
~~~

### Web 插件兼容范围

- 清单支持 `name`、`title` 或 `pluginName`、`version`、本地 HTML `main`、浏览器兼容的可选 `preload`。`platform` 可省略，声明时须包含 `win32`。
- `features[].cmds` 支持关键词、`regex`、`over`、`img`、`files` 和 `window`。正则使用 Rust regex 语法，前后瞻和反向引用不可用。文件命令的 `match` 按各项目名称匹配，`extensions` 只筛选文件。
- `img` 命令收到 PNG 数据 URL，编码后最多 16 MiB。`window` 命令可按窗口标题或应用名匹配，应用名规则可附加类名条件。载荷包含 `app`、`title`、`className`、`pid`、`hwnd`，读取到目录或可转换为文件 URL 时附带 `path`、`url`。
- 宿主通过 `window.wtools` 提供插件 API。支持 `onPluginEnter`、`onPluginOut`、`dbStorage`、基本的 `db` 和 `db.promises` 以及系统判断。`onPluginEnter` 收到 `code`、`type` 和 `payload`，一次性初始化放在页面脚本中。`copyText` 返回 `Promise<boolean>`，受 WebView 剪贴板权限约束。
- `setSubInput(onChange, placeholder, isFocus)` 创建插件内输入框，回调收到 `{ text }`。可用 `setSubInputValue`、`subInputFocus`、`subInputBlur`、`subInputSelect` 和 `removeSubInput` 操作输入框。`isDev()` 在开发目录返回 `true`，`getAppName()` 返回 `WTools`，`showNotification(body)` 显示短暂文本提示。
- 通过 `db.promises.postAttachment(id, data, type)`、`getAttachment(id)`、`getAttachmentType(id)` 和 `removeAttachment(id)` 管理插件自己的附件。写入接受 `Uint8Array`、`ArrayBuffer`、`Blob` 或 Base64，读取返回 `Uint8Array` 或 `null`。每条最多 8 MiB，本机合计最多 64 MiB、128 条。
- `over` 的匹配结果可在「匹配推荐」中置顶。`regex`、`over`、`img` 和 `files` 支持绑定快捷键，默认匹配剪贴板。`regex` 和 `over` 可开启「复制前台选中的文本」。捕获时会尝试保留并恢复原剪贴板，无法安全保存或取得文本时会跳过。
- 声明 `features[].mainPush: true` 后，可在插件详情开启「搜索栏推送」。聚合模式把匹配输入交给 `onMainPush`，接受数组或 `{ type: "list", data: [...] }`。选择回调返回 `true` 时打开插件并将选项交给 `onPluginEnter`。在「已安装插件」安装「文本工坊」示例后，可搜索 `文本统计 你好` 验证。
- 包含新版外链支持的 0.6.8 构建提供 `shellOpenExternal(url)`，前台聚焦的插件可在系统默认浏览器打开 HTTP / HTTPS 网页。普通外部链接与 `window.open()` 也交给默认浏览器；插件 WebView 不加载远程文档。任意文件读取、Node.js、原生二进制、Electron IPC、浏览器自动化、插件账户接口和 PouchDB 冲突语义不可用。
- 包含通用联网支持的开发构建提供 `wtools.request(url, options)`，普通插件可以通过宿主 HTTP 客户端调用外部 API，支持请求头、上传下载、超时和取消。页面原生 `fetch` 仍限于同源；开发用法与限制见 [插件开发指南](wtools-plugin-ai-guide.md#通用网络请求)。旧构建没有此接口。
- 新版合社日历作为普通 Web 插件，通过通用请求接口获取小米天气数据；在设置中搜索并添加城市，最多五个，无需自动定位。需要包含通用联网能力的宿主，无需日历专用接口或包指纹。
- 当前开发构建不再提供旧全局别名、旧 `/_atools/` 路由、指定版本 preload 替换或空占位接口。请更新为仓库内已迁移的插件；原生权限工具需配套当前包指纹。不会自动卸载插件或清空用户记录。
