# WTools 插件 AI 开发指南

本指南面向开发或移植 WTools Web 插件的人和 AI 编程助手，基于本仓库当前源码。面向已经发布的宿主时，按实际目标版本对应的标签或提交核对实现。

## 接到插件任务后

1. 从需求确定入口、输入、输出和目标宿主版本。检查项目约定、工作区状态和已有构建命令。增量开发时保留插件 `name`、已使用的功能 `code` 和数据格式。
2. 在 `plugin.json` 中声明实际支持的指令。从包内 HTML 和 `window.wtools.onPluginEnter` 跑通入口，再按需求加入持久化、联网或搜索栏推送。
3. 从目标版本的实现核对接口名、参数、返回值和授权范围。文件可以通过浏览器 `File` API 处理，也可使用宿主文件对话框授权后调用 `wtools.fs`。Windows 原生能力按宿主现有接口确认。
4. 交付时说明源码和产物位置、入口关键词、目标宿主以及实际验证结果。构建、测试、发布等操作按用户授权和所在仓库规则执行。

| 要确认的行为 | 源码入口 |
| --- | --- |
| 清单、指令规则和输入转换 | [manifest.rs](../src-tauri/src/plugins/manifest.rs) · [rules.rs](../src-tauri/src/plugins/manifest/rules.rs) |
| 插件窗口、页面策略与浏览器 API | [runtime.rs](../src-tauri/src/plugins/runtime.rs) · [protocol.rs](../src-tauri/src/plugins/runtime/protocol.rs) · [bridge.js](../src-tauri/src/plugins/bridge.js) |
| 搜索栏推送、网络请求及附件 | [main_push.rs](../src-tauri/src/plugins/main_push.rs) · [network.rs](../src-tauri/src/plugins/network.rs) · [attachments.rs](../src-tauri/src/plugins/attachments.rs) |
| 文件、窗口、图片剪贴板和数据库 | [files.rs](../src-tauri/src/plugins/files.rs) · [windows.rs](../src-tauri/src/plugins/runtime/windows.rs) · [image_clipboard.rs](../src-tauri/src/plugins/image_clipboard.rs) · [database.rs](../src-tauri/src/plugins/database.rs) |
| 导入、重载、市场与原生授权 | [installation.rs](../src-tauri/src/plugins/installation.rs) · [archive.rs](../src-tauri/src/plugins/archive.rs) · [market.rs](../src-tauri/src/plugins/market.rs) · [official.rs](../src-tauri/src/plugins/official.rs) |

给 AI 编程助手的任务可以用以下格式填写。

~~~text
目标 WTools 版本或源码提交：
目标用户和使用场景：
入口关键词、粘贴类型或前台窗口：
输入样例、期望结果和失败时的行为：
持久化、联网或原生能力需求：
现有项目位置、要保留的标识和数据：
交付形式与可执行的验收步骤：
~~~

## 快速开始

先体验宿主自带的文本工坊。在「设置中心 → 已安装插件」点击「安装文本工坊示例」，或者从源码仓库注册 `examples/text-workbench/`。在启动器搜索「文本工坊」打开。粘贴文本时可选择「用文本工坊处理」。在插件详情开启「搜索栏推送」后，切到聚合模式，输入 `文本统计 你好` 可看到动态结果。[文本工坊示例](../examples/text-workbench/)

### 最小插件示例

将以下两个文件保存到同一目录。插件按 Unicode 码点统计字符，组合字符和多码点 Emoji 可能计为多个字符。

**plugin.json**

~~~json
{
  "name": "wtools-char-count-demo",
  "title": "字符计数示例",
  "version": "1.0.0",
  "main": "index.html",
  "platform": ["win32"],
  "features": [
    {
      "code": "count",
      "mainPush": true,
      "cmds": ["计数字符"]
    },
    {
      "code": "count-input",
      "cmds": [
        { "type": "over", "label": "统计输入字符数", "minLength": 1, "maxLength": 4000 }
      ]
    }
  ]
}
~~~

**index.html**

~~~html
<!doctype html>
<html lang="zh-CN">
<head>
  <meta charset="utf-8">
  <meta name="viewport" content="width=device-width, initial-scale=1">
  <meta name="color-scheme" content="light dark">
  <title>字符计数示例</title>
</head>
<body>
  <label for="source">待统计文本</label>
  <textarea id="source" rows="6"></textarea>
  <p id="count" aria-live="polite"></p>
  <script>
    const api = window.wtools;
    const source = document.querySelector("#source");
    const count = document.querySelector("#count");

    function inputFrom({ code, payload }) {
      if (typeof payload !== "string") return "";
      if (code === "count-input") return payload;
      const keyword = /^计数字符(?:\s+|$)/;
      return keyword.test(payload) ? payload.replace(keyword, "") : "";
    }

    function countText(text) {
      return Array.from(text).length + " 个字符";
    }

    function render() {
      count.textContent = countText(source.value);
    }

    source.addEventListener("input", render);
    api?.onPluginEnter((entry) => {
      source.value = inputFrom(entry);
      render();
      source.focus();
    });

    api?.onMainPush((entry) => {
      const text = inputFrom(entry);
      return text ? [{ text: countText(text), title: "打开字符计数示例" }] : [];
    }, ({ code }) => code === "count");

    render();
  </script>
</body>
</html>
~~~

1. 在「设置中心 → 已安装插件 → 注册开发目录」选择示例目录。搜索 `计数字符` 并打开，在页面输入 `你好🙂`，应显示「3 个字符」。
2. 在启动器粘贴同一段文字，选择「统计输入字符数」，页面应带入原文。
3. 在插件详情打开「搜索栏推送」，使用聚合模式输入 `计数字符 你好🙂`。选择「3 个字符」应打开页面并带入 `你好🙂`。
4. 修改文件后，在插件详情点击「重载目录」，然后重新打开插件。

## plugin.json 配置

安装时从包根读取 `plugin.json`，清单最多 256 KiB。保存为 UTF-8 JSON，路径写成包内相对路径。

| 字段 | 用法 |
| --- | --- |
| `name` | 必填，稳定的安装标识，最长 120 字节。允许 ASCII 字母、数字和 `._-/@`，路径段不能为空、`.` 或 `..`。自行开发时使用独立名称，`dev/` 前缀由开发目录注册生成。 |
| `version` | 必填，非空字符串，最长 64 字节。市场发布使用 SemVer，如 `1.0.0`。 |
| `main` | 必填，指向包内实际存在的 `.html` 页面。 |
| `title`、`pluginName` | 可选，显示名依次取有效的 `title`、`pluginName`、`name`。 |
| `description`、`author`、`logo` | 可选，图标指向包内图片，安装列表使用的图标最多 64 KiB。 |
| `platform` | 可省略。填写时使用 `"win32"` 或包含 `"win32"` 的数组，清单和单个功能均可设置。 |
| `preload` | 可选，包内 UTF-8 浏览器脚本，最多 1 MiB。 |
| `pluginSetting` | 可选，声明初始与最小窗口尺寸。 |
| `features` | 最多 128 个功能。每个功能使用稳定的 `code`，最长 256 字节。可设 `explain` 或 `description`，每个功能最多 128 条 `cmds`，`mainPush` 用布尔值开启搜索栏推送能力。 |
| `tools` | 可选，最多 32 个供 MCP 调用的工具；每项有 `name`、`description`、`inputSchema`。名称为 1–48 个英文字母、数字、`_` 或 `-`，插件内唯一。说明最多 4096 字节，schema 须为 `type: "object"` 且最多 16 KiB。通过 `registerTool` 实现处理器。 |

### 指令类型

| `cmds` 项 | 匹配内容 | `onPluginEnter` 收到的类型和载荷 |
| --- | --- | --- |
| 关键词字符串 | 搜索词、启用的指令别名，或该关键词绑定的快捷键 | `text`，普通搜索传入搜索词，关键词快捷键传入对应关键词。直接从插件详情打开时使用第一个 Windows 功能的 `code` 和空字符串。 |
| `regex` 对象 | 输入文字或粘贴文本匹配 `match` | `regex`，原文本字符串。 |
| `over` 对象 | 按长度和 `exclude` 筛选文本，用作匹配推荐 | `over`，原文本字符串。 |
| `img` 对象 | 启动器收到剪贴板图片 | `img`，`data:image/png;base64,...` 字符串。PNG 编码最多 16 MiB。 |
| `files` 对象 | 启动器收到剪贴板文件或目录 | `files`，数组，每项有 `name`、`path`、`isFile`、`isDirectory`。 |
| `window` 对象 | 呼出启动器前的窗口符合 `match` | `window`，对象含 `app`、`title`、`className`、`pid`、`hwnd`，读取到目录时带 `path`，可转换时另带文件 `url`。 |

对象规则可以加 `label`。没有标签时依次使用功能说明、功能描述或插件显示名。

- `regex` 和 `over` 可用 `minLength`、`maxLength`、`exclude`。文本长度按 UTF-16 代码单元计算，输入另有 64 KiB 的 UTF-8 上限。正则使用 Rust regex 语法，可写裸表达式或 `/表达式/ims`，支持 `i`、`m`、`s`，不支持前后瞻或反向引用。
- `files` 的长度限制按项目数计算，最多 256 项。`match` 正则检查每个项目的文件名。`fileType` 可填 `"file"` 或 `"directory"`，`extensions` 用于筛选文件后缀，例如 `["json"]`。载荷中的路径不自动授予磁盘读写权限；使用宿主文件接口前通过文件对话框选择，或通过浏览器选择/拖入文件获取 `File` 对象。
- `window.match.app` 是可执行文件名数组，忽略大小写。可用 `match.className` 数组进一步限制应用规则，按原样匹配。`match.title` 是独立的标题正则，命中标题规则或满足应用规则即可匹配。

~~~json
[
  { "type": "regex", "label": "处理单行 JSON", "match": "^\\{.*\\}$", "maxLength": 4000 },
  { "type": "over", "label": "处理短文本", "minLength": 1, "maxLength": 4000 },
  { "type": "img", "label": "预览剪贴板图片" },
  { "type": "files", "label": "列出 JSON 文件", "fileType": "file", "extensions": ["json"], "maxLength": 20 },
  { "type": "window", "label": "查看资源管理器窗口", "match": { "app": ["explorer.exe"], "className": ["CabinetWClass"] } }
]
~~~

### 窗口尺寸与布局

`pluginSetting` 各字段可以独立省略，数值为整数逻辑像素。

| 字段 | 默认值 | 允许范围 |
| --- | --- | --- |
| `width` | 800 | 320–4096 |
| `height` | 570 | 240–2160 |
| `minWidth` | 410 | 320–4096，且不超过 `width` |
| `minHeight` | 300 | 240–2160，且不超过 `height` |

宿主创建窗口时会按显示器工作区、系统缩放和窗口边框收缩可用尺寸。再次进入已有窗口时沿用当时的尺寸。更新声明后重载包并重新打开窗口。

页面按真实视口布局，文本区和列表可用 `min-width: 0`、`min-height: 0` 释放 Flex 或 Grid 的收缩空间。顶部工具栏适应窄窗口和矮窗口，长内容在所在区域滚动。使用 `prefers-color-scheme` 或 `wtools.isDarkColors()` 适配主题，保留键盘焦点样式。使用 `setSubInput` 时为顶部输入框留出布局空间。

## 生命周期和入口参数

宿主先注入 `window.wtools`，再执行可选的 `preload`。preload 是普通浏览器脚本。需要操作 DOM 时，在页面里使用 `defer`、`DOMContentLoaded`、`onPluginReady` 或将脚本放在相关元素之后。

- `wtools.onPluginEnter(handler)` 注册入口处理函数，返回 `void`。页面就绪后收到首次 `{ code, type, payload }`，以后进入同一窗口会收到新的载荷。后一次有效注册会替换之前的回调，且可能重新分发当前入口。DOM 和按钮事件绑定应在页面初始化时完成，进入回调负责更新数据、视图和焦点。
- `wtools.onPluginReady(handler)` 注册初始化回调，可返回 Promise。页面 DOM 就绪后，按注册顺序等待启动阶段的回调完成，再分发入口、投递窗口消息并报告宿主就绪。应在页面启动脚本中注册。初始化阶段结束后再注册的回调异步执行，不再阻塞窗口就绪。回调失败会阻止本次进入，父窗口等待就绪会收到 `ERR_INITIALIZATION_FAILED`。
- `wtools.onPluginOut(handler)` 返回取消订阅函数。窗口隐藏时调用 `handler(false)`，关闭或页面卸载时调用 `handler(true)`，同一隐藏状态不重复通知。再次显示后可收到下一次隐藏通知。关闭回调为尽力通知，不会等待异步任务；进程终止或强制销毁时不保证完成，因此关键数据仍在用户操作时保存。
- `wtools.onPluginError(handler)` 订阅 SDK 调用的初始化、入口和异步事件回调错误，返回取消订阅函数；没有订阅者时交给浏览器错误报告机制。普通 API 的 rejected Promise 仍由调用方捕获。
- 异步加载用取消信号或操作序号处理过期结果，尤其是同一窗口短时间内多次进入的情况。

~~~js
const api = window.wtools;
let preferences;
api.onPluginReady(async () => {
  preferences = await api.db.promises.get("preferences");
});
api.onPluginEnter((entry) => {
  // 启动阶段的初始化已完成，可以使用 preferences。
});
const stopOut = api.onPluginOut((isKill) => {
  // 暂停计时器、取消请求。不要依赖此处的异步保存完成。
});
~~~

### 搜索栏推送

启用推送需要清单中存在 `mainPush: true` 的匹配指令、页面注册 `wtools.onMainPush(query, select?)`、用户开启「搜索栏推送」，并使用启动器的聚合模式。查询可能发生在隐藏窗口，因此注册回调应在页面初始化时完成。

1. `query({ code, type, payload })` 接收匹配的输入。当前推送候选来自搜索词或粘贴文本，`type` 为 `text`、`regex` 或 `over`。用「关键词 + 空格 + 内容」匹配时，`payload` 包含完整文本。
2. 查询返回数组、`{ type: "list", data: [...] }` 或其 Promise。结果项包含非空 `text`，可带 `title` 和业务 ID 等小型 JSON 字段。无候选时返回 `[]`。每组最多 12 项，序列化结果最多 64 KiB，单次查询或选择的宿主等待时间约 1.4 秒。
3. 选中具体结果时，`select` 收到原请求及 `option`。返回 `true` 或解析为 `true` 的 Promise 时打开插件，入口回调收到该 `option` 和 `from: "main"`。选择推送组的插件入口时也可能收到 `from: "main"`，此时可无 `option`。

查询保持轻量，避免修改数据。需要确认或聚焦窗口的操作放到插件页面中。

## 公开 API 参考

本节方法均通过 `window.wtools` 调用。进入、退出和搜索回调见[生命周期和入口参数](#生命周期和入口参数)。TypeScript 插件可以引入 [wtools.d.ts](../types/wtools.d.ts)。文件、子窗口、图片剪贴板和宿主持久化数据库为 0.7.1 起的新能力，旧 EXE 需要重新构建或升级后才能使用。

### 能力检测与错误码

`hasCapability(name)` 同步返回宿主是否实现该能力，不表示用户已授权。`getCapabilities()` 返回 Promise，解析为 `{ apiVersion, appVersion, features, permissions, limits }`；当前源码协议版本为 `1.3`。`getPermissions()` 返回当前 `clipboard`、`filesystem`、`network`、`shell` 四项许可的布尔值快照。撤销权限可立即影响后续调用，查询结果不构成永久授权。

能力标识为 `lifecycle.ready`、`lifecycle.out`、`files`、`clipboard.image`、`input.paste`、`notifications.system`、`features.dynamic`、`schedules`、`network.stream`、`windows`、`windows.ready`、`windows.messaging`、`windows.requests`、`database.persistence`、`database.conflicts`、`database.changes`、`errors.codes`。`limits` 包含 `childWindows`、`fileBytes`、`databaseBytes`、`messageBytes`、`queuedMessages`。面向旧宿主时先检查方法是否存在。

~~~js
const api = window.wtools;
if (api.hasCapability?.("windows.requests")) {
  const permissions = await api.getPermissions();
  if (permissions.shell) { /* 可以尝试使用窗口 API，仍需捕获拒绝。 */ }
}
~~~

通用文件、图片剪贴板、窗口、宿主数据库及运行状态请求的异常提供稳定的 `error.code` 和可读的 `message`。不要依赖中文错误消息判断分支。主要错误码如下：

| 错误码 | 含义 |
| --- | --- |
| `ERR_INVALID_ARGUMENT`、`ERR_INVALID_ENCODING` | 参数或文本编码无效 |
| `ERR_PERMISSION_DENIED` | 用户未授权、路径未选择或调用窗口不满足前台条件 |
| `ERR_NOT_FOUND`、`ERR_ALREADY_EXISTS` | 文件不存在或默认禁止覆盖 |
| `ERR_LIMIT_EXCEEDED` | 大小、数量或配额超过上限 |
| `ERR_IO`、`ERR_DATA_CORRUPT` | 磁盘操作失败或数据库损坏 |
| `ERR_WINDOW_CLOSED`、`ERR_PAGE_RELOADED` | 目标窗口关闭或页面重新加载 |
| `ERR_TIMEOUT`、`ERR_INITIALIZATION_FAILED` | 等待超时或初始化失败 |
| `ERR_ABORTED` | 流式网络请求已取消或读取会话已结束 |
| `ERR_NOT_SUPPORTED`、`ERR_REMOTE` | 对方未注册处理器或对方业务处理失败 |
| `ERR_NETWORK`、`ERR_INVALID_RESPONSE`、`ERR_OPERATION_FAILED` | 宿主连接、响应格式或其他操作错误 |
| `ERR_CALLBACK_FAILED` | SDK 订阅回调抛出了普通错误 |

数据库修订冲突仍以返回对象报告，并附带 `code: "ERR_CONFLICT"`，不改为抛异常。文件对话框取消仍返回 `null`。浏览器原生 API、插件业务代码、旧网络/附件接口和官方专用协议可能保留各自的错误约定，不保证所有异常都具备相同字段。

| 调用 | 返回值与行为 |
| --- | --- |
| `getAppName()`、`getAppVersion()` | 宿主名称和版本字符串。插件自身版本由插件清单维护。 |
| `isDev()` | 布尔值，开发目录副本为 `true`。 |
| `isWindows()`、`isMacOS()`、`isLinux()` | Windows 宿主分别返回 `true`、`false`、`false`。 |
| `isDarkColors()` | 布尔值，读取当前 WebView 的 `prefers-color-scheme`。 |
| `showNotification(body)` | `Promise<void>`。接受非空白字符串，在插件窗口显示约 4.5 秒，新提示替换旧提示。 |
| `copyText(text)` | `Promise<boolean>`。通过宿主写入文本剪贴板，请求正文上限 2 MiB。写入失败返回 `false`，权限拒绝时 Promise 以 `NotAllowedError` 拒绝。 |
| `shellOpenExternal(url)` | `Promise<boolean>`。前台可见且聚焦的插件窗口可打开不带账号密码的 HTTP(S) 绝对地址，成功返回 `true`，失败时 Promise 拒绝。 |
| `getFileIcon(path)` | `Promise<string \| null>`。传入本机文件或目录的绝对路径，返回可直接用于 `<img src>` 的 PNG Data URL；无法读取图标时返回 `null`。复用宿主图标缓存，优先使用不小于 48 像素的图标，已登记的插件窗口和后台推送窗口均可调用。仅提取固定本地磁盘上的图标，不读取网络盘、UNC 路径或 `.url` 文件。 |
| `shellShowItemInFolder(path)` | `Promise<boolean>`。在 Windows 文件资源管理器中定位文件或目录。要求绝对路径且目标存在，仅前台可见且聚焦的插件窗口可调用；成功返回 `true`，无权限、路径无效或定位失败时 Promise 拒绝。 |
| `setSubInput(onChange, placeholder?, isFocus?)` | `void`。创建或复用顶部输入框，回调参数为 `{ text: string }`。默认占位符为空，默认聚焦。 |
| `setSubInputValue(text)` | `Promise<boolean>`。更新值并聚焦，异步触发变更回调。 |
| `subInputFocus()`、`subInputBlur()`、`subInputSelect()` | 布尔值，分别聚焦、取消焦点、聚焦并全选。 |
| `removeSubInput()` | `Promise<boolean>`。移除顶部输入框。 |

输入框尚未创建时，修改值、焦点、选区和移除操作返回或解析为 `false`。

### 扩展公开接口（协议 1.3）

以下能力从 WTools 0.8.0 起提供，使用前检查 `hasCapability`；旧的 0.7.1 EXE 需重新构建或升级至 0.8.0 或更新版本。它们使用 WTools 的参数、异步返回值和权限约定，不承诺与同名 uTools API 直接兼容。

新增能力标识：`clipboard.files`、`input.typeString`、`screen.displays`、`screen.capture`、`screen.color`、`plugins.redirect`、`database.bulk`、`database.sync`、`ai.chat`、`ai.tools`、`tools.mcp`。能力存在不代表已设置模型服务、登录同步服务器或启用 MCP。

#### 文件剪贴板与模拟输入

| 方法 | 行为 |
| --- | --- |
| `copyFile(paths)` | `paths` 为一个路径或路径数组，最多 256 项；复制文件/目录引用，返回 `Promise<boolean>`，不复制磁盘内容。 |
| `getCopiedFiles()` | 返回 `Promise<Array<{ name, path, isFile, isDirectory }>>`，没有文件时为 `[]`。读取失败会拒绝。返回的路径不自动授予文件读写权限。 |
| `hideMainWindowPasteFile(paths)` | 将已授权的文件/目录引用粘贴到呼出 WTools 前记录的原应用，成功后隐藏当前插件窗口。 |
| `hideMainWindowTypeString(text)` | 不使用剪贴板，通过 Windows Unicode 输入向原应用发送文本；最多 16384 个 UTF-16 代码单元，禁止 NUL。失焦、撤权或窗口关闭时停止，失败前可能已经输入部分文字；不要自动重试。 |

文件复制/读取需要「剪贴板」和「文件」权限；粘贴文件还需「系统操作」权限；模拟输入沿用粘贴接口的「剪贴板」和「系统操作」权限。以上方法均要求插件前台聚焦。复制或粘贴的文件须位于插件私有目录，或先经文件对话框授权，不支持 UNC 和重解析点。模拟输入受 Windows 完整性级别、目标应用的 Unicode 输入支持以及当前焦点影响。

#### 显示器、截图与取色

普通插件可使用下列接口，不需要官方截图插件身份。接口需要「系统操作」权限；截图、框选和取色还要求调用时插件前台聚焦，后台任务不能悄悄截图。

| 方法 | 返回的 Promise 值 |
| --- | --- |
| `getAllDisplays()` | 显示器数组，每项 `{ id, name, bounds, workArea, scaleFactor, isPrimary }`。显示器布局变化后重新查询，不能永久保存枚举 ID。 |
| `getPrimaryDisplay()` | 主显示器或 `null`。 |
| `getCursorScreenPoint()` | 物理桌面坐标 `{ x, y }`，支持负坐标。 |
| `getDisplayNearestPoint(point)` | 包含该点或距离最近的显示器。 |
| `getDisplayMatching(rect)` | 与 `{ x, y, width, height }` 交集最大的显示器；无交集时取距矩形中心最近的显示器。 |
| `screenToDipPoint(point, displayId)` / `dipToScreenPoint(point, displayId)` | 在物理桌面坐标与指定显示器内部 DIP 坐标之间转换。DIP 的 `(0, 0)` 是该显示器左上角；明确传入显示器 ID，避免混合 DPI 下的全局逻辑坐标歧义。 |
| `screenToDipRect(rect, displayId)` / `dipToScreenRect(rect, displayId)` | 同上，并换算宽高。 |
| `captureDisplay({ displayId?, delay? }?)` | 指定显示器或全部显示器的截图数组：`{ id, bounds, scaleFactor, data }`；`data` 为 PNG Data URL。 |
| `screenCapture({ delay? }?)` | 用户框选的 `{ bounds, data }`；Esc/右键或切走窗口取消时为 `null`。拖动后松开确认，Enter 确认当前选区，没有选区时选择整个虚拟桌面。 |
| `screenColorPick()` | `{ hex, rgb: { r, g, b }, position: { x, y } }`，或取消时的 `null`；在桌面快照上单击/Enter 选择颜色。 |

所有 `bounds` 和截图像素均使用物理像素。宿主临时隐藏调用窗口后捕获，结束时恢复仍存活的窗口；用户切走时不强行抢回焦点。公开屏幕选择全局至多一个，60 秒自动取消，`delay` 为 0–5000 毫秒。虚拟桌面最多 4000 万像素，单张 PNG 最多 24 MiB；屏幕权限撤销或页面重载时丢弃结果。公开接口不包含官方编辑器的标注、贴图管理或屏幕录像源。

~~~js
const api = window.wtools;
if (api.hasCapability("screen.capture")) {
  const image = await api.screenCapture();
  if (image) document.querySelector("#preview").src = image.data;
}
~~~

#### 批量文档与手动同步

`db.bulkDocs(docs)` 同步返回按输入顺序排列的结果数组；`db.promises.bulkDocs(docs)` 是异步版本。每批 1–256 项，沿用单文档 1 MiB、整库 16 MiB 的限制。更新携带最新 `_rev`，删除携带 `{ _id, _rev, _deleted: true }`。按顺序执行，同批重复 ID 也会做修订检查。参数错误和冲突按项返回，其他成功项仍可落盘；批次只写盘一次并产生一次 `operation: "bulkDocs"` 的变更通知。整库超限或落盘失败会拒绝整批，不将内存结果当作写入成功。

`db.sync(resolution?)` 手动同步当前插件的文档和 `dbStorage`，不包含附件、临时目录或私有文件。需要已登录私有同步服务器、插件前台聚焦及「文件」「网络」权限，每次由宿主弹窗确认。返回 `{ status }`，状态为 `uploaded`、`downloaded`、`upToDate`、`cancelled`；冲突时返回 `{ status: "conflict", revision }`。数据库下载先比较同步开始时的本地快照，本地期间有写入则拒绝覆盖。

首次发现本地和云端内容不同且没有共同基线时，也会返回冲突。插件应让用户比较和选择后传 `{ revision, useRemote: true/false }` 再调用；这会覆盖整份本地或云端数据库，不是逐文档合并。版本变化后旧确认失效。云端副本被删除时不会自动重新上传旧数据。下载成功后发布 `scope: "all", operation: "sync"` 的数据库通知。此接口是显式手动同步，不提供自动云端复制或 `onDbPull`。

#### 插件跳转

`redirect(pluginName, featureCode)` 返回 `Promise<boolean>`，按目标清单的稳定 `name` 和功能 `code` 打开已启用插件，传入空文本载荷。要求当前插件前台聚焦且有「系统操作」权限；目标不存在或已停用时拒绝。它不按显示名称猜测，也不允许通过跳转绕过目标插件权限。

#### AI 对话与工具

`ai(options, onChunk?)` 和 `allAiModels(connection)` 通过宿主 `request` 访问兼容 OpenAI Chat Completions 的服务，受「网络」权限、取消和超时限制。宿主不内置云端模型、额度或 API Key，插件自行提供 `baseUrl`（如 `https://example.com/v1`）和可选 `apiKey`。密钥不写入宿主统一配置，也不出现在 SDK 的服务错误消息里。

`ai` 需要 `model` 和 1–256 条 `messages`，可传 `temperature`、`maxTokens`、`signal`、`timeout`（每轮 1–120000 毫秒）。返回 `{ content, reasoningContent, model?, usage? }`；`usage` 是最后一轮服务返回的用量。传 `onChunk({ content, reasoningContent })` 或 `stream: true` 时读取 SSE，支持跨网络块拼接；单次流式响应最多 4 MiB，单个 SSE 事件最多 1 MiB。回调可以返回 Promise，异常会中止读取。

`registerTool(name, handler)` 在当前页面注册工具并返回取消注册函数。工具处理器为 `(args, { signal? }) => JSON可序列化的值或Promise`，由插件校验业务参数。供模型调用时，在 `ai` 的 `tools` 中填写兼容 OpenAI 的 `function` 定义，只执行此次请求列明并已注册的工具。可用 `maxToolRounds` 限制自动执行轮数，默认 4，范围 0–8；到达上限仍请求工具时拒绝。每页最多 64 个处理器，单项工具结果最多 1 MiB。模型输出属于不可信输入，处理器应依据参数和现有宿主权限执行操作。

~~~js
const api = window.wtools;
api.registerTool("count_text", ({ text }) => {
  if (typeof text !== "string") throw new Error("text 须为字符串");
  return { count: Array.from(text).length };
});
const result = await api.ai({
  baseUrl: "https://your-provider.example/v1",
  apiKey: userProvidedKey,
  model: userSelectedModel,
  messages: [{ role: "user", content: "计算你好世界的字符数" }],
  tools: [{ type: "function", function: { name: "count_text", description: "统计字符数",
    parameters: { type: "object", properties: { text: { type: "string" } }, required: ["text"] } } }]
});
~~~

示例中的 `userProvidedKey` 和 `userSelectedModel` 由插件界面的真实配置提供，不能以示例域名或占位密钥发起生产请求。`allAiModels({ baseUrl, apiKey?, signal?, timeout? })` 请求该服务的 `/models`，返回服务实际给出的模型数组。

#### MCP 对外工具服务

在「设置中心 → HTTP 服务」设置 Bearer Token、启用 HTTP 服务，再打开「提供插件 MCP 工具」。默认关闭；不允许无 Token 开放。客户端使用 `http://127.0.0.1:<端口>/mcp` 和 `Authorization: Bearer <Token>` 连接。实现无会话的 Streamable HTTP JSON 响应，支持 `initialize`、`ping`、`tools/list`、`tools/call` 和初始化通知；不提供 SSE GET 通道、资源、提示词或进度上报。协议版本支持 `2025-03-26`、`2025-06-18`、`2025-11-25`。服务只监听本机，校验 Host/Origin，不提供跨站 CORS。

在 `plugin.json` 声明工具，并在启动脚本中注册同名处理器：

~~~json
"tools": [{ "name": "count_text", "description": "统计字符数",
  "inputSchema": { "type": "object", "properties": { "text": { "type": "string" } }, "required": ["text"] } }]
~~~

上述为合并到现有清单对象的字段片段。处理器可复用前面的 `registerTool("count_text", ...)`。外部工具名是 `wtools_<安装ID>_<工具名>`，客户端通过 `tools/list` 获取，避免不同插件重名。清单 schema 传给客户端，宿主检查实参为 JSON 对象，插件处理器负责完整参数校验。未声明的处理器只能由本页 AI 使用，不对 MCP 暴露。

宿主按需加载插件并等待 `onPluginReady`，可在隐藏页面调用工具。工具须有「系统操作」权限，具体 API 仍检查自身权限及前台条件；后台工具不能调用要求聚焦的截图、模拟输入或文件写入。每页同一时刻只执行一个 MCP 调用，全宿主最多 8 个，实参最多 64 KiB，工具结果最多 120 KiB，执行等待最多 30 秒。取消/超时通过 `context.signal` 通知处理器；处理器应主动响应，已发生的业务副作用不会回滚。关闭服务、撤权、页面重载或窗口销毁时取消等待。

当前不提供 Node.js/Electron 兼容层、uBrowser、内置 FFmpeg/Sharp 或支付/购买授权接口。这些能力需要独立运行时、二进制分发或业务服务，不应以成功占位返回值模拟。

### 通用文件接口

以下接口均返回 Promise，并受插件「文件」权限控制。路径只支持本地磁盘，不支持 UNC、设备路径、符号链接、目录联接和其他重解析点。文件本身的 Windows 访问权限仍然生效。

| 调用 | 返回值与行为 |
| --- | --- |
| `getPluginLocalDataPath()` | 当前安装标识独占的数据目录绝对路径。 |
| `getPluginTempPath()` | 当前安装标识独占的临时工作目录绝对路径；当前宿主不自动清空，不能假定重启后为空。 |
| `showOpenDialog(options?)` | `string[]` 或用户取消时的 `null`。默认选一个文件；`properties` 可设 `openFile`、`openDirectory`、`multiSelections`，文件和目录模式不能混用。 |
| `showSaveDialog(options?)` | 用户选定的文件绝对路径或 `null`；只选择路径，不立即创建文件。 |
| `fs.readFile(path, encoding?)` | 默认 `Uint8Array`；`encoding: "utf8"` 返回字符串，无效 UTF-8 会拒绝。单项最多 16 MiB。 |
| `fs.writeFile(path, data, options?)` | 写入成功为 `true`。接受字符串、Blob、ArrayBuffer 或类型化数组，字符串编码为 UTF-8。最多 16 MiB。默认拒绝覆盖，覆盖须传 `{ overwrite: true }`；父目录必须存在。 |
| `fs.mkdir(path)` | 递归创建目录，成功为 `true`。 |
| `fs.readDir(path)` | 返回 `{ name, isFile, isDirectory, isSymlink }[]`，不递归，最多 4096 项。链接可以列出，不能跟随访问。 |
| `fs.stat(path)` | 返回 `{ isFile, isDirectory, size, modifiedAt }`；时间为 Unix 毫秒，无法获取时为 `null`。 |

相对路径以插件私有数据目录为根。私有数据和工作目录可直接访问；外部文件/目录必须先由当前插件的宿主对话框选择。打开文件仅授予读取；选择目录授予该目录及子项读写；保存对话框授予选定文件读写，不授予整个父目录。每个插件会话最多保留 256 项选择，主窗口关闭或撤销文件权限时清除；子窗口共享主窗口的授权。

对话框要求插件窗口可见且聚焦，写文件和创建目录也要求当前请求窗口聚焦；后台推送窗口可读取已有授权路径或私有文件，不能弹出对话框或写文件。目录授权会允许插件修改该目录内已有文件，请使用准确的标题说明用途。

对话框 `options` 支持 `title`、本地绝对路径 `defaultPath`、`filters: [{ name, extensions: ["txt"] }]`；仅打开对话框支持 `properties`。接口不提供任意磁盘删除或执行文件的能力。

从 WTools 0.8.1 起，`hasCapability("files.rename")` 表示宿主支持批量重命名。通过 `fs.pickRenameEntries(options)`、`fs.getCopiedRenamePaths()` 或启动器的 `files` 入口取得会话内的精确路径授权。从 WTools 0.8.2 起，设置 `pluginSetting.renameDrop: true` 可接收插件窗口的系统拖放，监听 `window` 的 `wtools-rename-drop` 事件可读取 `event.detail` 路径数组。重命名授权仅允许读取命名所需的元数据和更改这些项目的名称。

调用 `fs.inspectRenameEntries(paths)` 获取每个项目的路径、名称、身份和时间等信息。把路径、ID、身份以及新名称传给 `fs.checkRenameBatch(changes)` 预览冲突。每批最多 256 项，目标须在原目录。前台调用 `fs.executeRenameBatch(changes)` 后，宿主显示确认对话框，执行前重新检查，并在失败时尝试恢复原名。返回数据包含更新后的项目，或需要手动恢复的路径。

~~~js
const api = window.wtools;
const paths = await api.showOpenDialog({
  title: "选择要读取的文本", filters: [{ name: "文本", extensions: ["txt", "md"] }],
});
if (paths?.length) {
  const text = await api.fs.readFile(paths[0], "utf8");
  const destination = await api.showSaveDialog({ title: "保存处理结果" });
  if (destination) await api.fs.writeFile(destination, text.trim(), { overwrite: true });
}
~~~

### 图片剪贴板

- `copyImage(image)` 返回 `Promise<boolean>`，成功为 `true`。接受 PNG Data URL、PNG 二进制 Blob/ArrayBuffer/类型化数组，或 HTMLCanvasElement。
- `getClipboardImage()` 返回 `Promise<string | null>`。有图片时返回 PNG Data URL，没有图片时返回 `null`；剪贴板占用或其他读取错误会拒绝。

两者均需要「剪贴板」权限以及可见、聚焦的普通插件窗口。输入和输出 PNG 编码最多 24 MiB，图片最多 4000 万像素。只做图片读写，不包含桌面捕获；截图仍使用官方截图接口。

~~~js
const image = await window.wtools.getClipboardImage();
if (image) document.querySelector("img").src = image;
// Canvas 绘制完成后：await window.wtools.copyImage(canvas);
~~~

### 向原应用粘贴与系统通知

`hideMainWindowPasteText(text)` 和 `hideMainWindowPasteImage(image)` 返回 `Promise<boolean>`，成功为 `true`。图片接受与 `copyImage` 相同的 PNG 输入；文本须非空且不超过 2 MiB。两者需要「剪贴板」及「系统操作」权限，并要求当前普通插件窗口聚焦。宿主恢复从目标应用呼出 WTools 时记录的窗口，写入剪贴板并发送粘贴快捷键，成功后隐藏当前插件窗口。此处隐藏的是插件窗口，方法名不表示与 uTools 的窗口模型完全相同。

子窗口沿用所属主窗口的原应用上下文。没有原窗口、目标窗口关闭、焦点改变、权限或完整性级别不允许时会拒绝；不会退回到向任意当前窗口发送按键。粘贴可能改写剪贴板，发送失败时也可能已将结果留在剪贴板。当前只提供文本和 PNG，不包含文件粘贴、逐字输入或任意键鼠模拟。

`showSystemNotification(body, { featureCode? }?)` 返回 `Promise<boolean>`，需要「系统操作」权限，允许后台插件调用。正文为 1–255 个 UTF-16 代码单元，标题取插件显示名。由 Windows Shell 原生通知机制显示；返回 `true` 表示系统接受请求，不保证用户已经看到通知，实际展示受系统通知设置影响。每插件最多 3 条未结束通知，宿主合计最多 32 条，60 秒后清理。

点击通知时重新检查插件是否可用，再进入 `featureCode` 对应功能；未指定时进入插件默认功能。插件停用、卸载或撤销系统操作权限时清理通知。原有 `showNotification` 继续显示窗口内提示，行为不变。

### 动态功能与插件定时任务

`getFeatures()`、`setFeature(feature)`、`removeFeature(code)` 都返回 Promise。`getFeatures` 仅返回当前插件的动态功能；`setFeature` 新增或替换同 code 动态功能，`removeFeature` 删除动态功能，成功为 `true`。字段沿用清单功能定义，须提供稳定的 `code` 和有效 `cmds`。不能覆盖或删除清单静态功能。每插件最多 64 个动态功能，与静态功能合计不超过 128 个，单次定义最多 64 KiB。

功能写盘后立即参与现有搜索、指令管理和快捷键解析。重启、升级及重载开发目录时保留；新版清单出现同 code 静态功能时静态定义优先。插件索引整体最多 8 MiB，超限写入失败并保留已有数据。`mainPush` 仍受用户的搜索栏推送开关控制。动态功能元数据不授予额外文件或系统权限。

~~~js
await window.wtools.setFeature({
  code: "favorite-docs", explain: "打开我的文档收藏", cmds: ["文档收藏"],
});
// onPluginEnter 中根据 entry.code === "favorite-docs" 处理业务。
~~~

插件任务使用以下接口，需要「系统操作」权限：

| 调用 | 返回值与行为 |
| --- | --- |
| `requestSchedule({ code, label, trigger })` | 在聚焦的插件窗口弹出宿主确认，允许并写盘成功后返回 `true`，取消为 `false`。同 code 替换需要再次确认。 |
| `getSchedules()` | 返回当前插件的任务、启用状态、上次结果和成功/失败次数。 |
| `removeSchedule(code)` | 移除当前插件任务，成功为 `true`。执行中的任务不能修改或移除，需等待结束或关闭插件中断执行。 |
| `onScheduleTrigger(handler)` | 注册一个任务处理器，接收 `{ code, runId }`，可返回 Promise；返回取消订阅函数。应在启动脚本中注册。 |

`trigger` 为未来 Unix 毫秒时间戳（一次性），或 `{ cron, startTime?, endTime? }`（本地时间的五段 Cron）。一次性任务领取后禁用并保留结果，按需移除；重复任务到 `endTime` 后禁用。每插件最多 16 项，宿主合计最多 128 项；每插件最多一个任务执行中，宿主合计最多四个。

任务只在 WTools 运行时执行，不注册 Windows 计划任务、不唤醒系统。一次性任务到时后的首次检查会执行；Cron 不补跑离线错过的分钟。领取记录先持久化，防止重启和时钟回退导致同一分钟重复执行。回调正常完成记录成功，抛错或超时记录失败；等待页面就绪最多 15 秒，业务处理最多 30 秒。宿主重启时将未结束任务标记为中断，不自动重复执行已领取的一次性任务。执行外部副作用时仍应使用业务 ID 防止重复。

任务可在隐藏的插件主窗口运行，但后台不能绕过文件写入、粘贴、对话框等接口的前台条件。可执行网络请求、数据库操作和系统通知。停用/卸载或撤销系统操作权限后不再执行；任务记录仍保留，同标识重装/重新授权后，尚未完成且未过期的任务可以继续执行。可以用 `getSchedules` 检查、移除历史记录。

~~~js
const api = window.wtools;
api.onScheduleTrigger(async ({ code }) => {
  if (code === "drink-water") await api.showSystemNotification("该喝水了");
});
// 在用户点击按钮时申请；先注册处理器，不能只在 onPluginEnter 中注册。
// await api.requestSchedule({ code: "drink-water", label: "每小时喝水提醒", trigger: { cron: "0 * * * *" } });
~~~

### 当前窗口和子窗口

窗口操作受「系统操作」权限控制，除 `getCurrentWindow()`、`getWindowType()`、消息订阅外均为异步调用。只能控制当前窗口和由其创建的子窗口。后台推送窗口不能显示或控制窗口。

| 调用 | 行为 |
| --- | --- |
| `getCurrentWindow()` | 返回当前窗口句柄，其 `id` 为 `null`。 |
| `createBrowserWindow(url, options?)` | `Promise<窗口句柄>`；`url` 为相对包根的 HTML 路径，可带 query/hash。主窗口可创建最多 4 个子窗口，宿主合计最多 20 个；子窗口不能再创建子窗口。 |
| `getWindowType()` | `"main"` 或 `"child"`。 |
| `sendToParent(data)` | 子窗口向父窗口发送 JSON 消息，成功为 `true`。 |
| `onWindowMessage(handler)` | 回调接收 `{ source, data }`，返回取消订阅函数。`source` 为宿主生成的窗口标识。 |

窗口句柄提供 `show()`、`hide()`、`close()`、`focus()`、`minimize()`、`maximize()`、`unmaximize()`、`center()`、`startDragging()`、`setSize(width, height)`、`setPosition(x, y)`、`setAlwaysOnTop(boolean)`、`isVisible()`、`getBounds()`、`postMessage(data)`、`whenReady(timeout?)`、`request(data, options?)` 和 `onClosed(handler)`。普通成功操作返回 `true`；`isVisible` 返回布尔值；`getBounds` 返回逻辑像素的外窗口原点与内容区宽高 `{ x, y, width, height }`。拖动要求请求窗口聚焦。`onClosed` 返回取消订阅函数，只用于子窗口句柄；当前页面关闭使用 `onPluginOut`。

子窗口选项为 `title`、`width`（默认 640）、`height`（480）、`minWidth`（160）、`minHeight`（120）、`resizable`（true）、`decorations`（true）、`transparent`（false）、`alwaysOnTop`（false）。宽度为 160–4096，高度为 120–2160，最小尺寸不得超过初始尺寸。定位也使用逻辑像素。句柄所有方法返回 Promise；此 API 不返回 Electron BrowserWindow。

子窗口加载当前插件包资源、注入同一 preload 和 `wtools`，共享该插件的宿主数据库与文件授权，但不继承官方工具原生授权。主窗口销毁、插件停用/重载/卸载时关闭子窗口；撤销系统操作权限也关闭子窗口。关闭当前主窗口后，其页面未必还能收到关闭请求的响应。

消息负载必须可 JSON 序列化，窗口请求总计最多 128 KiB。创建返回时不保证子页面已完成初始化，`await child.whenReady()` 等待其启动回调完成。默认等待 15 秒，可指定 1–30000 毫秒。主窗口和子窗口都在启动脚本中安装消息监听或请求处理器。

`postMessage` 和 `sendToParent` 现在通过宿主队列投递，就绪前最多排队 64 项、合计 1 MiB；返回 `true` 仅代表宿主接收，不代表业务执行完成。按入队顺序投递，不保证异步业务的完成顺序。队列不落盘，页面重载会丢弃旧消息，关闭会清理队列。

需要结果时用 `child.request(data, { timeout? })` 或子页面的 `requestParent(data, { timeout? })`。对方通过 `onWindowRequest((data, { source, requestId }) => result)` 注册一个处理器，可返回 Promise；返回取消订阅函数。成功解析为业务返回值（`undefined` 经传输变为 `null`），失败以错误码拒绝，没有处理器为 `ERR_NOT_SUPPORTED`。默认超时 15 秒，范围 1–30000 毫秒，每页最多 64 个在途请求。超时不会撤销对方已经开始或排队的业务操作，写入等操作由插件自行使用业务 ID 防止重复执行。

子窗口关闭或重载时，父页对应的在途请求会拒绝；调用页卸载时清理其请求。对子窗口的关闭订阅收到 `{ id }`。此机制不提供跨进程重启的可靠队列。初始化回调不要等待自身 `whenReady()`，也不要形成互相等待对方初始化或窗口消息的依赖环。

~~~js
// 父页面，details.html 必须随插件打包。
const details = await window.wtools.createBrowserWindow("details.html", {
  title: "详情", width: 720, height: 480,
});
await details.whenReady();
await details.setAlwaysOnTop(true);
details.onClosed(({ id }) => console.log("子窗口已关闭", id));
const result = await details.request({ type: "getSelection" });
// details.html 在启动脚本中：
// window.wtools.onWindowRequest((data) => data.type === "getSelection" ? { text: "选中内容" } : null);
~~~

### 通用网络请求

`wtools.request(url, options?)` 由 Rust HTTP 客户端处理，已登记的插件窗口和后台推送窗口均可调用。`url` 为不带账号密码的 HTTP(S) 绝对地址或 `URL` 对象。页面原生 `fetch` 只能访问同源资源。

| 选项 | 约定 |
| --- | --- |
| `method` | 默认 `GET`，支持 `GET`、`HEAD`、`POST`、`PUT`、`PATCH`、`DELETE`、`OPTIONS`。GET 和 HEAD 不接受正文。 |
| `headers` | 接受 `HeadersInit`，如对象、键值对数组或 `Headers`。宿主控制 `Host`、`Content-Length`、连接控制、代理认证和压缩协商等请求头。 |
| `body` | 接受浏览器 `BodyInit`，例如字符串、`FormData`、`Blob` 和二进制缓冲区。JSON 要显式序列化并设置内容类型。 |
| `signal` | `AbortSignal`，用于取消在途请求。宿主在销毁窗口时取消该窗口的请求。 |
| `timeout` | 整数毫秒，1–120000，默认 30000，包含响应读取时间。 |
| `stream` | 默认 `false`；为 `true` 时响应正文使用 ReadableStream 分块交付。 |
| `onDownloadProgress` | 仅流式模式可用，回调收到 `{ received, total }`，单位字节；无法获知总长度时 `total` 为 `null`。 |

请求正文最多 16 MiB，请求参数和响应元数据各最多 32 KiB，请求头最多 64 项。普通模式响应最多 32 MiB，完整接收后交给页面；每窗口最多 8 项，宿主合计最多 32 项。HTTP 客户端最多跟随 10 次重定向，Cookie 与 WebView 分开。

流式模式收到响应头后返回 `Response`，通过 `response.body.getReader()` 或浏览器的流转换处理正文，可用于 SSE 原始数据与下载进度。每窗口最多 4 条流，宿主合计最多 16 条，与普通请求分别计数。单流响应最多 1 GiB，宿主排队缓冲最多 1 MiB，交付块最多 64 KiB；消费者读取慢时停止继续拉取网络块。超过 30 秒没有读取且缓冲已满时终止。总超时仍为 1–120000 毫秒，不是无限长连接。必须消费正文，或调用 `response.body.cancel()` / AbortController 取消。

窗口销毁、页面重载或撤销网络权限时清理流。中途失败会使正文读取拒绝，已返回的响应头不表示下载成功。进度反映交付给页面的数据量，不保证与文件写盘进度一致；进度回调异常交给 `onPluginError`。SSE 的事件解析、断线重连及 Last-Event-ID 由插件实现。

~~~js
const controller = new AbortController();
const response = await window.wtools.request("https://example.com/events", {
  stream: true, timeout: 120000, signal: controller.signal,
  onDownloadProgress: ({ received, total }) => console.log(received, total),
});
if (!response.ok) throw new Error("HTTP " + response.status);
const reader = response.body?.getReader();
const decoder = new TextDecoder();
if (reader) {
  try {
    while (true) {
      const { done, value } = await reader.read();
      if (done) break;
      const text = decoder.decode(value, { stream: true });
      // 将 text 追加至业务解析缓冲；块边界不等于行或 SSE 事件边界。
    }
  } finally { await reader.cancel(); }
}
~~~

返回 `Promise<Response>`。HTTP 4xx 和 5xx 仍返回响应，调用方检查 `response.ok`。通用网络错误抛出 `TypeError`，正文超限可抛出 `RangeError`，超时为 `TimeoutError`，使用默认取消原因时为 `AbortError`。只接受表中列出的选项。

~~~js
async function postJson(url, data, signal) {
  const response = await window.wtools.request(url, {
    method: "POST",
    headers: { "Content-Type": "application/json" },
    body: JSON.stringify(data),
    timeout: 15000,
    signal,
  });
  if (!response.ok) throw new Error("请求失败，HTTP " + response.status);
  return response.json();
}
~~~

### 插件数据

插件的偏好和文档由 Rust 宿主持久化到 `%LOCALAPPDATA%\WTools\plugin-databases\<安装标识>.json`，普通安装和开发目录副本各用独立标识，同一插件的主窗口和子窗口共享记录。宿主按数据库分别加锁。只读请求在文件大小、创建时间和修改时间均未变化时可复用已解析的数据。写入和同步会重新读取并校验磁盘数据，写入采用锁内修订检查及原子替换，写盘成功后才返回成功。单个数据库最多 16 MiB，单文档或设置值最多 1 MiB，ID/键为 1–1024 字节且不含控制字符。

首次使用时自动导入旧 WebView localStorage 中的 `wtools:doc:`、`wtools:kv:` 记录；原始记录保留为备份，不会在后续启动时重复导入。已有磁盘记录优先。损坏的 JSON、超限数据或磁盘写入失败会报告错误并保留原始数据，不会用空库覆盖。卸载插件保留本机数据库，同标识重装可继续使用；这些记录仍为本机数据，不自动参与云同步。

| 数据 | 接口与返回值 |
| --- | --- |
| 偏好或小型设置 | `dbStorage.getItem(key)` 读出 JSON 值，缺项为 `null`。`setItem(key, value)` 和 `removeItem(key)` 返回 `void`，写入 `undefined` 等同于移除。 |
| 单条结构化记录 | `db.put(doc)` 保存整条文档，返回 `{ ok: true, id, rev }`，未提供有效 `_id` 时生成 ID。`db.get(id)` 返回含 `_id`、`_rev` 的文档或 `null`。 |
| 查找和删除文档 | `db.allDocs(filter?, options?)` 返回文档数组，可传 ID 前缀或 ID 数组。0.8.13 起单次最多传入 4096 个 ID，响应上限 16 MiB，超限返回 `ERR_LIMIT_EXCEEDED`。用 `hasCapability("database.pagination")` 检测支持。同步方法和 `db.promises.allDocs` 均支持第二个参数 `{ offset: 0, limit: 100 }`，offset 从 0 开始，limit 为 1–4096。无过滤或按前缀时按 ID 排序，ID 数组按传入顺序保留重复项并跳过缺失项，分页应用于匹配结果。`db.remove(doc)` 或 `db.remove(id, rev)` 删除已有文档时必须提供最新 `_rev`，成功返回 `{ ok: true, id }`，不存在时也返回成功。 |

更新已有文档必须携带最新 `_rev`；创建新文档不传 `_rev`。更新或删除冲突时返回 `{ error: true, name: "conflict", message, id }`，不会覆盖已有数据。调用方必须检查返回值，重新读取后由业务决定合并或提示用户。`put` 不会修改传入对象；成功后用返回的 `rev` 更新本地副本。

`db.promises` 提供同名异步 CRUD 方法，与同步方法共享宿主数据库，推荐页面业务使用异步方法。同步 `db`、`dbStorage` 使用同源同步请求以兼容旧调用方式，会阻塞当前页面，不适合大量操作。权限不限制插件访问自己的数据库；I/O、格式和配额错误会抛出异常或拒绝 Promise。直接操作 `localStorage` 的业务数据不属于宿主数据库，也不参与此次迁移。

`db.onChanged(handler)` 订阅当前插件的文档/键值变更，返回取消订阅函数。事件仅在写盘成功后发往同一插件的主窗口和子窗口（包含发起窗口）；读取、冲突和失败写入不会触发。载荷为 `{ scope, operation, id, rev, sequence, source }`：`scope` 为 `documents`、`storage` 或导入时的 `all`；`operation` 为 `put`、`remove`、`kvSet`、`kvRemove`、`migrate`；`id`、`rev` 可为 `null`；`source` 为写入窗口标识。`sequence` 为持久化递增序号。

通知是变更提示，不附带文档正文，也不是历史回放。监听器应重新读取所需记录，必要时合并刷新。发现序号跳跃、重载或重新订阅时重新获取数据；外部手动编辑数据库文件、附件同步和直接操作浏览器 localStorage 不在此通知范围内。

~~~js
const stopChanges = window.wtools.db.onChanged(async (change) => {
  if (change.scope === "documents" && change.id === "note") {
    const current = await window.wtools.db.promises.get("note");
    // 根据 current 更新视图。
  }
});
~~~

~~~js
const db = window.wtools.db.promises;
const doc = await db.get("note") ?? { _id: "note", text: "" };
doc.text = "新内容";
const saved = await db.put(doc);
if (saved.error) {
  // 重新读取后让用户决定如何合并，不要直接覆盖。
  await window.wtools.showNotification(saved.message);
} else {
  doc._rev = saved.rev;
}
~~~

二进制附件单独保存在宿主附件库，通过 `wtools.db.promises` 操作当前插件的附件。

| 调用 | 解析结果 |
| --- | --- |
| `postAttachment(id, data, contentType?)` | 写入成功返回 `{ ok: true, id }`，重复 ID 返回含 `error: true`、`name: "conflict"`、`message`、`id` 的对象。接受 `ArrayBuffer`、类型化数组、`DataView`、`Blob` 或 Base64 字符串，默认 MIME 类型为 `application/octet-stream`。 |
| `getAttachment(id)` | `Uint8Array` 或 `null`。 |
| `getAttachmentType(id)` | `{ type, length, md5, digest }` 或 `null`。 |
| `removeAttachment(id)` | `{ ok: true, id }`，缺项时也返回成功。 |

附件 ID 非空、最多 512 字节且无控制字符。单项最多 8 MiB，本机的插件附件合计最多 64 MiB、128 条。处理重复 ID 返回值，也要捕获格式、配额和 I/O 异常。更新附件时可先写入新 ID，再更新文档中的引用。

## 宿主隔离与官方原生接口

用户可在「权限管理」调整插件的宿主 API 许可。宿主在每次调用时检查当前配置，关闭的能力返回拒绝响应。剪贴板许可控制内容匹配入口、文本/图片剪贴板和备忘录复制粘贴。文件许可控制文件内容入口、文件对话框和 `fs`、图标、定位、附件、备忘录和待办接口，撤销时清除会话文件授权。网络许可控制 `wtools.request`，撤销时取消在途请求。系统操作许可控制窗口、外链、文件定位、进程操作、hosts 和网页快开接口，撤销时关闭通用子窗口。文件定位、hosts、网页快开同时需要文件许可。插件自身的宿主数据库不需要额外文件权限；浏览器本地存储和浏览器主动选文件仍由 WebView 管理。

插件页面及其脚本、样式、字体和 WebAssembly 模块随包提供。WebView 的 CSP 允许包内脚本和 WebAssembly 编译（`wasm-unsafe-eval`），禁用 JavaScript `eval` 和 `new Function`，限制框架及外部资源，Worker 可从同源或 Blob 创建。处理用户文本时用 `textContent` 或表单值渲染。联网获取业务数据用 `wtools.request`，网页交给系统默认浏览器打开。受信任的普通链接点击和插件发起的 HTTP(S) 新窗口请求也可以由宿主转交，受前台窗口检查约束。[窗口运行](../src-tauri/src/plugins/runtime.rs) · [内容策略](../src-tauri/src/plugins/runtime/protocol.rs)

受限的原生路由位于 `/_wtools/`。官方工具使用以下保留标识。

| 工具 | 标识 |
| --- | --- |
| 备忘录 | `wtools-memo` |
| hosts 切换 | `wtools-hosts` |
| ToDo 待办 | `wtools-todo` |
| 进程与端口管理 | `wtools-process-killer` |
| 网页快开 | `wtools-web-launcher` |
| 截图工具 | `wtools-screenshot` |

### 截图工具原生协议（0.7.1 起）

仅授权的 `wtools-screenshot` 窗口可通过同源 POST 调用以下路由，JSON 请求和响应使用 camelCase。普通插件使用协议 1.3 的 `captureDisplay`、`screenCapture` 和 `screenColorPick`，不能直接调用此处官方编辑器协议。每次调用均检查当前插件身份及所需权限；后台推送窗口不能调用。

| 路由 | 操作与返回值 | 权限 |
| --- | --- | --- |
| `/_wtools/screenshot` | `status` → `{ native: true, pin }`；`capture`（`delay`: 0–5000 ms）→ `{ bounds: { x, y, width, height }, data }`；`overlay` 显示覆盖虚拟桌面的框选窗口；`restore` 恢复编辑窗口 | 系统操作 |
| `/_wtools/screenshot` | `pin`（PNG Data URL `data`）创建独立置顶贴图；贴图自身用 `ready`、`drag`、`resizePin`（比例 `scale`: 0.1–4）和 `closePin` | 系统操作 |
| `/_wtools/screenshot-clipboard` | `read` → `{ data }`；`write`（PNG Data URL `data`）→ `{ copied: true }` | 剪贴板 |
| `/_wtools/screenshot-save` | `save`（PNG Data URL `data`）打开系统 PNG 保存对话框 → `{ saved, path? }`；用户取消时 `saved: false` | 文件 |

`status` 只报告协议是否可用；`restore` 和 `closePin` 允许在撤销权限后完成窗口恢复或关闭。截图需要前台聚焦的编辑器发起；宿主隐藏编辑器后捕获原始像素，插件解码图片并准备好框选层后调用 `overlay`。失败时必须调用 `restore`，宿主另设 20 秒未进入框选的恢复兜底。活动框选期间重复启动同一插件不会重新显示编辑器。裁剪和标注由插件本机 Canvas 完成。

虚拟桌面和输入 PNG 最多 4000 万像素，输入 PNG 编码最多 24 MiB，同时最多 8 张贴图。贴图只能执行自己的窗口操作，不能发起截图、读剪贴板或保存。关闭、停用、重载或卸载编辑器时关闭其贴图。此实现通过现有自定义协议访问，不新增 Tauri invoke 命令或扩大窗口 capability。

市场和本地导入的官方包需要包含 `wtools-official.sig`。宿主用内置公钥验证 Ed25519 签名，签名覆盖包内文件的路径和内容。开发目录的正式签名检查由明确的本机注册操作替代，宿主按原始清单的保留标识启用对应的开发授权。普通插件使用独立标识，通过 `window.wtools` 的公开接口访问宿主。[官方授权实现](../src-tauri/src/plugins/official.rs) · [官方签名脚本](../scripts/sign-official-plugin.mjs)

移植时逐项检查旧宿主调用。将 `window.utools`、`window.ztools` 换成目标版本实际提供的 `window.wtools` 方法，将 Node.js、CommonJS 和 Electron IPC 调用改为已支持的 Web API 或明确授权的宿主能力。一次性初始化放在页面脚本中，每次进入使用 `onPluginEnter`。旧 `/_atools/` 路由、气象专用路由和旧窗口占位方法应按业务用途迁移，例如天气查询可直接使用 `wtools.request`。需要增加宿主命令时同步核对 [Rust 注册](../src-tauri/src/main.rs)、[构建命令清单](../src-tauri/build.rs)和[窗口权限](../src-tauri/capabilities/)。

## 打包、发布和验收

1. 静态项目直接使用包含清单的目录。有前端构建流程的项目，先生成生产产物，再确认清单、HTML、图标和可选 preload 都在产物内。Vite 可设置 `base: "./"`，让切分脚本和样式从包内相对路径加载。
2. 从「已安装插件 → 注册开发目录」选择产物目录。宿主保存的是快照，跳过隐藏项目、重解析点和 `node_modules`。更新后点击「重载目录」并重新打开。如果修改了清单 `name`，需重新注册。卸载开发副本会移除快照和入口，源目录及本地数据可继续使用。
3. ZIP 的根目录直接放置 `plugin.json` 和页面资源。WTools 也接受兼容的 ZPX、ASAR。包最大 48 MiB，解包后最多 128 MiB、8000 个文件。可在「已安装插件 → 导入插件」预览和安装。

从仓库根目录执行以下示例命令。将路径改为实际产物目录，ZIP 输出到目录外。

~~~powershell
$pluginDir = (Resolve-Path -LiteralPath '.\dist\wtools-char-count').Path
$zip = Join-Path (Get-Location) 'dist\wtools-char-count-1.0.0.zip'
Compress-Archive -Path (Join-Path $pluginDir '*') -DestinationPath $zip
tar -tf $zip
(Get-FileHash -LiteralPath $zip -Algorithm SHA256).Hash.ToLowerInvariant()
~~~

市场目录使用 `schemaVersion: 1`。发布条目中的 `name` 和 `version` 与包内清单一致，同时填写 `minWtoolsVersion`、ZIP 文件名、精确字节数和 SHA-256。更新时保留 `name` 并提高版本。市场的 SHA-256 用于校验下载包，官方原生授权使用包内 Ed25519 签名。[市场目录格式](guide.md#配置官方插件目录) · [目录解析](../src-tauri/src/plugins/market.rs)

### Windows 验收

- 用目标版本的 WTools 分别注册目录和导入 ZIP，确认两种入口加载的是预期资源。验证关键词、受支持的粘贴类型、窗口规则或推送结果，并检查空输入和快速重复进入。
- 在初始尺寸、最小尺寸、较矮窗口和目标 Windows 缩放比例下，检查长内容、焦点和主要按钮。涉及剪贴板或前台窗口时，用真实 Windows 应用完成操作。
- 有持久化时分别验证空数据与已有数据。用独立样本验证覆盖、删除和同步冲突。联网插件验证正常响应、非 2xx、超时和取消。
- 有宿主改动时，按仓库规则和用户授权执行相关构建与检查，然后用生成的 EXE 验证入口。交付时分别记录构建、自动检查和 Windows 实机的结果。[宿主构建说明](../README.md#从源码构建)

### 常见问题

| 现象 | 检查位置 |
| --- | --- |
| 导入时找不到清单或入口 | 用 `tar -tf` 确认包根有 `plugin.json`，`main` 的路径、大小写和扩展名与包内文件一致。 |
| 页面空白或资源 404 | 检查产物目录、资源相对路径、打包后的模块以及外部 CDN 或开发服务器依赖。 |
| 插件打开后没有载荷 | 确认入口类型和 `code`。从已安装详情直接打开时，`payload` 为空字符串。 |
| 搜索栏没有动态结果 | 检查聚合模式、插件的推送开关、匹配输入、回调注册，以及返回项的 `text` 和回包时限。 |
| 修改后仍显示旧页面 | 重新生成产物，重载开发目录，再打开插件。 |
| 官方工具 ZIP 提示未授权 | 使用与目标宿主兼容且签名有效的市场包。维护官方工具时，在本机注册开发目录进行联调。 |
