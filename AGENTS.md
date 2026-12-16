# WTools 开发规则

WTools 是 Windows x64 桌面启动器与 Web 插件宿主。前端使用 Vue 3 和 Vite，宿主使用 Rust、Tauri 2 和 WebView2。

## 源码入口

- 应用从 `src-tauri/src/main.rs` 启动。各窗口的页面入口在 `ui/windows/`，主窗口入口是 `ui/windows/main/app.js`。组件在 `ui/components/`，设置中心与插件管理组件在 `ui/components/settings/`。变更页面地址时同步核对 `vite.config.js` 和 `src-tauri/tauri.conf.json`，备忘提醒的窗口 URL 在 `src-tauri/src/plugins/memos.rs`。前端通过 `ui/host/index.js` 和 `ui/host/*.ts` 调用 Tauri，图片与图标在 `ui/assets/`，公共样式、交互和主题代码在 `ui/shared/`。
- Rust 源码按职责组织在 `src-tauri/src/` 的 `app/`、`launcher/`、`clipboard/`、`input/`、`search/`、`settings/`、`desktop/`、`platform/`、`plugins/` 和 `sync/`，由各目录的 `mod.rs` 声明模块，`main.rs` 负责应用启动和命令注册。
- 启动器搜索从 `ui/launcher/useLauncherSearch.js` 和 `src-tauri/src/launcher/search.rs` 查起。启动器行为逻辑在 `ui/launcher/`，设置状态和保存队列在 `ui/settings/`。本地文件搜索从 `ui/components/LocalSearch.vue`、`src-tauri/src/search/local.rs` 和 `src-tauri/src/search/everything.rs` 查起。
- WTools Web 插件的清单校验、窗口运行、自定义协议和浏览器 API 分别在 `src-tauri/src/plugins/` 的 `manifest.rs`、`runtime.rs`、`runtime/protocol.rs` 和 `bridge.js`。用随附的 `examples/text-workbench/` 验证 WTools 插件功能。官方工具的页面和清单位于独立的 [插件仓库](https://github.com/Oceanusc/wtools-plugins)，专用原生接口由 WTools 宿主提供。
- 开发或移植 WTools 插件前阅读 [WTools 插件 AI 开发指南](docs/wtools-plugin-ai-guide.md)，并按目标宿主版本核对清单、接口和验收步骤。

## 开发规范

- 用户未指定版本时，以 WTools 更新接口 [GitHub Releases 最新正式版](https://api.github.com/repos/Oceanusc/wtools-open-source/releases/latest) 的 `tag_name` 为基准，将补丁号加一作为下一版。该版本发布前的所有改动共用同一版本号，不随修改、会话或提交次数递增。无法确认线上版本时保留当前版本号并说明情况。
- 变更版本号时，同步更新 `package.json`、`src-tauri/Cargo.toml`、`src-tauri/tauri.conf.json` 和 `README.md`，用 Cargo 更新 `src-tauri/Cargo.lock` 中的 `wtools` 版本，提交前核对五处一致。
- 修改前先看 `git status --short`，保留已有改动。沿用相关模块和依赖，把格式调整和重构限于当前任务。
- 修改 Tauri 接口时同时核对 Rust 与前端的命令名、入参、返回值和事件字段。新增或删除命令时检查 `src-tauri/src/main.rs` 的注册、`src-tauri/build.rs` 的命令清单及 `src-tauri/capabilities/` 的授权。只授权实际调用的窗口，保留插件隔离。
- WTools 的本地配置使用 `%LOCALAPPDATA%\WTools` 数据目录。写入 `state.json` 的设置沿用 `Preferences::update`，先写盘再更新内存。新增字段要兼容缺字段的 WTools 配置文件，清空、卸载和同步冲突用隔离的测试数据验证。

## 文件维护

- 用户操作、插件兼容范围或构建命令变化时，同步 `README.md` 的相关段落。当前行为以 WTools 源码为准。
- 依赖变化时，用包管理器更新 `pnpm-lock.yaml` 或 `src-tauri/Cargo.lock`。`ui-dist/`、`src-tauri/target/`、`dist/` 和自动生成的权限文件都是生成产物，按 `.gitignore` 维护。
- 主项目源码、Tauri 配置、PowerShell 脚本和 CI 工作流使用 LF 换行，覆盖范围见 `.gitattributes` 与 `.editorconfig`。
- 更新 Everything 内置压缩包时，同步核对 `src-tauri/src/search/everything.rs` 的嵌入路径和 `licenses/` 下的对应许可。默认工具和 Windows 设置数据位于 `src-tauri/resources/`。发布 ZIP 使用 `scripts/package-everything.ps1`。

## 怎么验收

- 命令从仓库根目录运行。缺少前端依赖时先运行 `pnpm install --frozen-lockfile`。改前端或缺少 `ui-dist/` 时运行 `pnpm run build`。
- 变更 Tauri 命令注册、清单或窗口授权时，用 PowerShell 7 运行 `./scripts/check-tauri-commands.ps1`。Windows CI 也会运行此检查。
- 改 Rust、Tauri 配置、权限或嵌入资源时，确保 `ui-dist/` 已生成，再在 Windows 的 Developer PowerShell 运行以下命令。涉及已有 Rust 测试覆盖的逻辑时，用相同选项运行相关 `cargo test`。

  ```powershell
  cargo check --locked --target x86_64-pc-windows-msvc --manifest-path .\src-tauri\Cargo.toml
  ```

- 涉及全局快捷键、窗口焦点、剪贴板、Everything 或插件窗口时，按 [README](README.md#从源码构建) 重新构建 EXE，在 Windows 实测受影响的入口。交付时说明验证结果和未验证项。
