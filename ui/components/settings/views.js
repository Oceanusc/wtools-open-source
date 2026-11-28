import ztoolsIcons from "../../assets/ztools-icons.js";

export const settingsGroups = [
  [
    { view: "settings", label: "通用设置", icon: ztoolsIcons.settings },
    { view: "shortcuts", label: "快捷键", icon: ztoolsIcons.keyboard, searchPlaceholder: "搜索快捷键或别名..." },
    { view: "installed", label: "已安装插件", icon: ztoolsIcons.plugin, searchPlaceholder: "搜索已安装插件..." },
    { view: "market", label: "插件市场", icon: ztoolsIcons.store, searchPlaceholder: "搜索插件市场..." },
    { view: "providers", label: "提供商", icon: ztoolsIcons.providers, searchPlaceholder: "搜索供应商或模型..." },
    { view: "mcp", label: "MCP 服务", icon: ztoolsIcons.mcp, searchPlaceholder: "搜索 MCP 服务..." },
    { view: "data", label: "我的数据", icon: ztoolsIcons.database },
    { view: "scheduledTasks", label: "定时任务", icon: ztoolsIcons.clock, searchPlaceholder: "搜索定时任务..." },
    { view: "permissions", label: "权限管理", icon: ztoolsIcons.shield, searchPlaceholder: "搜索插件权限..." },
    { view: "commands", label: "所有指令", icon: ztoolsIcons.list, searchPlaceholder: "搜索指令、来源或别名" },
    { view: "localCommands", label: "本地启动", icon: ztoolsIcons.folder, searchPlaceholder: "搜索本地启动项..." },
    { view: "sync", label: "数据同步", icon: ztoolsIcons.cloud },
    { view: "debug", label: "调试日志", icon: ztoolsIcons.terminal },
    { view: "httpService", label: "HTTP 服务", icon: ztoolsIcons.globe },
  ],
];

const views = new Map(settingsGroups.flat().map((entry) => [entry.view, entry]));

export function settingsView(view) {
  return views.get(view);
}

export function isSettingsView(view) {
  return views.has(view);
}
