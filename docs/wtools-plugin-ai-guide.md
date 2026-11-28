# WTools 插件 AI 开发指南

本指南面向开发或移植 WTools Web 插件的人和 AI 编程助手，基于本仓库当前源码。面向已经发布的宿主时，按实际目标版本对应的标签或提交核对实现。

## 接到插件任务后

1. 从需求确定入口、输入、输出和目标宿主版本。检查项目约定、工作区状态和已有构建命令。增量开发时保留插件 `name`、已使用的功能 `code` 和数据格式。
2. 在 `plugin.json` 中声明实际支持的指令。从包内 HTML 和 `window.wtools.onPluginEnter` 跑通入口，再按需求加入持久化、联网或搜索栏推送。
3. 从目标版本的实现核对接口名、参数、返回值和授权范围。文件内容由用户选择或拖入后交给浏览器 `File` API 处理。Windows 原生能力按宿主现有接口确认。
4. 交付时说明源码和产物位置、入口关键词、目标宿主以及实际验证结果。构建、测试、发布等操作按用户授权和所在仓库规则执行。

| 要确认的行为 | 源码入口 |
| --- | --- |
| 清单、指令规则和输入转换 | [manifest.rs](../src-tauri/src/plugins/manifest.rs) · [rules.rs](../src-tauri/src/plugins/manifest/rules.rs) |
| 插件窗口、页面策略与浏览器 API | [runtime.rs](../src-tauri/src/plugins/runtime.rs) · [protocol.rs](../src-tauri/src/plugins/runtime/protocol.rs) · [bridge.js](../src-tauri/src/plugins/bridge.js) |
| 搜索栏推送、网络请求及附件 | [main_push.rs](../src-tauri/src/plugins/main_push.rs) · [network.rs](../src-tauri/src/plugins/network.rs) · [attachments.rs](../src-tauri/src/plugins/attachments.rs) |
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
- `files` 的长度限制按项目数计算，最多 256 项。`match` 正则检查每个项目的文件名。`fileType` 可填 `"file"` 或 `"directory"`，`extensions` 用于筛选文件后缀，例如 `["json"]`。路径可用来展示或识别上下文。读取内容时请在插件窗口让用户选择或拖入文件。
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

宿主先注入 `window.wtools`，再执行可选的 `preload`。preload 是普通浏览器脚本。需要操作 DOM 时，在页面里使用 `defer`、`DOMContentLoaded` 或将脚本放在相关元素之后。

- `wtools.onPluginEnter(handler)` 注册入口处理函数，返回 `void`。页面就绪后收到首次 `{ code, type, payload }`，以后进入同一窗口会收到新的载荷。后一次有效注册会替换之前的回调，且可能重新分发当前入口。DOM 和按钮事件绑定应在页面初始化时完成，进入回调负责更新数据、视图和焦点。
- `wtools.onPluginOut(handler)` 返回 `void`，当前通过页面的 `pagehide` 事件调用 `handler(false)`。可在这里清理计时器或观察器。关键数据在用户操作时保存。
- 异步加载用取消信号或操作序号处理过期结果，尤其是同一窗口短时间内多次进入的情况。

### 搜索栏推送

启用推送需要清单中存在 `mainPush: true` 的匹配指令、页面注册 `wtools.onMainPush(query, select?)`、用户开启「搜索栏推送」，并使用启动器的聚合模式。查询可能发生在隐藏窗口，因此注册回调应在页面初始化时完成。

1. `query({ code, type, payload })` 接收匹配的输入。当前推送候选来自搜索词或粘贴文本，`type` 为 `text`、`regex` 或 `over`。用「关键词 + 空格 + 内容」匹配时，`payload` 包含完整文本。
2. 查询返回数组、`{ type: "list", data: [...] }` 或其 Promise。结果项包含非空 `text`，可带 `title` 和业务 ID 等小型 JSON 字段。无候选时返回 `[]`。每组最多 12 项，序列化结果最多 64 KiB，单次查询或选择的宿主等待时间约 1.4 秒。
3. 选中具体结果时，`select` 收到原请求及 `option`。返回 `true` 或解析为 `true` 的 Promise 时打开插件，入口回调收到该 `option` 和 `from: "main"`。选择推送组的插件入口时也可能收到 `from: "main"`，此时可无 `option`。

查询保持轻量，避免修改数据。需要确认或聚焦窗口的操作放到插件页面中。

## 公开 API 参考

本节方法均通过 `window.wtools` 调用。进入、退出和搜索回调见[生命周期和入口参数](#生命周期和入口参数)。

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

### 通用网络请求

`wtools.request(url, options?)` 由 Rust HTTP 客户端处理，已登记的插件窗口和后台推送窗口均可调用。`url` 为不带账号密码的 HTTP(S) 绝对地址或 `URL` 对象。页面原生 `fetch` 只能访问同源资源。

| 选项 | 约定 |
| --- | --- |
| `method` | 默认 `GET`，支持 `GET`、`HEAD`、`POST`、`PUT`、`PATCH`、`DELETE`、`OPTIONS`。GET 和 HEAD 不接受正文。 |
| `headers` | 接受 `HeadersInit`，如对象、键值对数组或 `Headers`。宿主控制 `Host`、`Content-Length`、连接控制、代理认证和压缩协商等请求头。 |
| `body` | 接受浏览器 `BodyInit`，例如字符串、`FormData`、`Blob` 和二进制缓冲区。JSON 要显式序列化并设置内容类型。 |
| `signal` | `AbortSignal`，用于取消在途请求。宿主在销毁窗口时取消该窗口的请求。 |
| `timeout` | 整数毫秒，1–120000，默认 30000，包含响应读取时间。 |

请求正文最多 16 MiB，响应正文最多 32 MiB，请求参数和响应元数据各最多 32 KiB。请求头最多 64 项。每个窗口最多 8 项在途请求，全部插件合计最多 32 项。HTTP 客户端最多跟随 10 次重定向，Cookie 与 WebView 分开。响应正文完整接收后交给页面，流式读取、SSE 和在途下载进度不在当前接口范围内。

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

插件的偏好和文档存放在独立的 WebView 本地存储，普通安装和开发目录副本各用独立标识。用稳定的插件名和数据版本迁移已有记录，读取失败时保留原数据。临时计算结果优先放在内存。

| 数据 | 接口与返回值 |
| --- | --- |
| 偏好或小型设置 | `dbStorage.getItem(key)` 读出 JSON 值，缺项为 `null`。`setItem(key, value)` 和 `removeItem(key)` 返回 `void`，写入 `undefined` 等同于移除。 |
| 单条结构化记录 | `db.put(doc)` 保存整条文档，返回 `{ ok: true, id, rev }`，未提供有效 `_id` 时生成 ID。`db.get(id)` 返回含 `_id`、`_rev` 的文档或 `null`。 |
| 查找和删除文档 | `db.allDocs(prefix?)` 返回文档数组，可按 ID 前缀查找。`db.remove(idOrDoc)` 接受字符串 ID 或带 `_id` 的文档，返回 `{ ok: true, id }`。 |

`db.promises` 提供同名异步 CRUD 方法，与同步方法共享数据。`_rev` 标识保存后的修订，插件自行协调并发写入。宿主的数据同步功能提供设置同步与附件同步。`dbStorage` 和 `db` 的 WebView 记录保存在本机。

二进制附件单独保存在宿主附件库，通过 `wtools.db.promises` 操作当前插件的附件。

| 调用 | 解析结果 |
| --- | --- |
| `postAttachment(id, data, contentType?)` | 写入成功返回 `{ ok: true, id }`，重复 ID 返回含 `error: true`、`name: "conflict"`、`message`、`id` 的对象。接受 `ArrayBuffer`、类型化数组、`DataView`、`Blob` 或 Base64 字符串，默认 MIME 类型为 `application/octet-stream`。 |
| `getAttachment(id)` | `Uint8Array` 或 `null`。 |
| `getAttachmentType(id)` | `{ type, length, md5, digest }` 或 `null`。 |
| `removeAttachment(id)` | `{ ok: true, id }`，缺项时也返回成功。 |

附件 ID 非空、最多 512 字节且无控制字符。单项最多 8 MiB，本机的插件附件合计最多 64 MiB、128 条。处理重复 ID 返回值，也要捕获格式、配额和 I/O 异常。更新附件时可先写入新 ID，再更新文档中的引用。

## 宿主隔离与官方原生接口

用户可在「权限管理」调整插件的宿主 API 许可。宿主在每次调用时检查当前配置，关闭的能力返回拒绝响应。剪贴板许可控制内容匹配入口、`copyText` 和备忘录复制粘贴。文件许可控制文件内容入口、图标、定位、附件、备忘录和待办接口。网络许可控制 `wtools.request`，撤销时取消在途请求。系统操作许可控制外链、文件定位、进程操作、hosts 和网页快开接口。文件定位、hosts、网页快开同时需要文件许可。浏览器自身的本地存储和用户主动选择文件由 WebView 的浏览器机制管理。

插件页面及其脚本、样式、字体和 WebAssembly 模块随包提供。WebView 的 CSP 允许包内脚本和 WebAssembly 编译（`wasm-unsafe-eval`），禁用 JavaScript `eval` 和 `new Function`，限制框架及外部资源，Worker 可从同源或 Blob 创建。处理用户文本时用 `textContent` 或表单值渲染。联网获取业务数据用 `wtools.request`，网页交给系统默认浏览器打开。受信任的普通链接点击和插件发起的 HTTP(S) 新窗口请求也可以由宿主转交，受前台窗口检查约束。[窗口运行](../src-tauri/src/plugins/runtime.rs) · [内容策略](../src-tauri/src/plugins/runtime/protocol.rs)

受限的原生路由位于 `/_wtools/`。官方工具使用以下保留标识。

| 工具 | 标识 |
| --- | --- |
| 备忘录 | `wtools-memo` |
| hosts 切换 | `wtools-hosts` |
| ToDo 待办 | `wtools-todo` |
| 进程与端口管理 | `wtools-process-killer` |
| 网页快开 | `wtools-web-launcher` |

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
