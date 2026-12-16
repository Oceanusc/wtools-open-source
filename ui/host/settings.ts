import { invoke, listen } from "./index.js";

// Keep these JSON contracts aligned with settings/, input/wake.rs and settings/shortcuts.rs.
export interface GeneralConfig {
  terminalType: string;
  terminalCustomCommand: string;
  searchPlaceholder: string;
  showRecentInSearch: boolean;
  showMatchRecommendation: boolean;
  localAppSearch: boolean;
  spaceOpenCommand: boolean;
  tabKeyFunction: string;
  tabTargetCommand: string;
  autoPaste: string;
  mainWindowSleep: boolean;
  mainWindowSleepSeconds: number;
  autoClear: string;
  hideMainWindowOnPluginEsc: boolean;
  autoBackToSearch: string;
  pluginDefaultHeight: number;
  proxyEnabled: boolean;
  proxyUrl: string;
  devtoolsMode: string;
  disableGpu: boolean;
}

export interface AppearanceUpdate {
  windowOpacity?: number;
  lightBgOpacity?: number;
  darkBgOpacity?: number;
  primaryColor?: string;
  customColor?: string;
  wallpaperOpacity?: number;
  wallpaperBlur?: number;
  clearWallpaper?: boolean;
  clearAvatar?: boolean;
}

export interface AppearanceSnapshot {
  windowOpacity: number;
  lightBgOpacity: number;
  darkBgOpacity: number;
  primaryColor: string;
  customColor: string;
  wallpaperOpacity: number;
  wallpaperBlur: number;
  // Omitted on unrelated writes, null when cleared.
  wallpaperDataUrl?: string | null;
  avatarDataUrl?: string | null;
}

export interface WakeConfig {
  position: "primary" | "cursor" | "lastActive" | "remember";
  blockedApps: string[];
  floatingBall: boolean;
  floatingBallText: string;
  floatingBallDoubleClickCommand: string;
  showTrayIcon: boolean;
  ignoreFullscreenHotkeys: boolean;
}

export interface Provider {
  id: string;
  category: string;
  name: string;
  baseUrl: string;
  apiKey: string;
  model: string;
  enabled: boolean;
}

export interface McpService {
  id: string;
  name: string;
  transport: string;
  commandOrUrl: string;
  args: string;
  enabled: boolean;
}

export interface ScheduledTask {
  commandId?: string;
  id: string;
  name: string;
  cron: string;
  command: string;
  enabled: boolean;
  lastRunMinute?: number | null;
  lastResult?: string | null;
}

export interface HttpConfig {
  enabled: boolean;
  mcpEnabled: boolean;
  port: number;
  token: string;
}

export interface DataSummary {
  configDir: string;
  totalBytes: number;
  pluginCacheBytes: number;
  backupBytes: number;
  recoveryNeeded: boolean;
  databaseBytes: number;
  clipboardBytes: number;
  profileBytes: number;
  runningPlugins: { name: string; windows: number; privateBytes: number | null; bytes: number }[];
  stateBytes: number;
  pluginCount: number;
  clipboardCount: number;
}

export interface ShortcutsSnapshot {
  launcherHotkey: string;
  commandHotkeys: { commandId: string; shortcut: string }[];
  aliases: { commandId: string; aliases: string[] }[];
}

export const settingsHost = {
  general: (config: GeneralConfig | null = null): Promise<GeneralConfig> =>
    invoke("launcher_general_settings", { config }),
  appearance: (config: AppearanceUpdate | null = null): Promise<AppearanceSnapshot> =>
    invoke("launcher_appearance_config", { config }),
  pickWallpaper: (): Promise<AppearanceSnapshot | null> => invoke("pick_search_wallpaper"),
  pickAvatar: (): Promise<AppearanceSnapshot | null> => invoke("pick_search_avatar"),
  wake: (config: WakeConfig | null = null): Promise<WakeConfig> => invoke("launcher_wake_config", { config }),
  blockLastWindow: (): Promise<WakeConfig> => invoke("launcher_wake_block_last"),
  providers: (providers: Provider[] | null = null): Promise<Provider[]> =>
    invoke("settings_providers_config", { providers }),
  mcp: (services: McpService[] | null = null): Promise<McpService[]> =>
    invoke("settings_mcp_config", { services }),
  tasks: (tasks: ScheduledTask[] | null = null): Promise<ScheduledTask[]> =>
    invoke("settings_scheduled_tasks", { tasks }),
  onTasksChanged: (handler: () => void): Promise<() => void> => listen("scheduled-tasks-changed", handler),
  permissions: (permissions: Record<string, string[]> | null = null): Promise<Record<string, string[]>> =>
    invoke("settings_permissions_config", { permissions }),
  http: (config: HttpConfig | null = null): Promise<HttpConfig & { running: boolean }> =>
    invoke("settings_http_service", { config }),
  debugLogs: (enabled: boolean | null = null, clear: boolean | null = null): Promise<{ enabled: boolean; logs: string[] }> =>
    invoke("settings_debug_logs", { enabled, clear }),
  restoreBackup: (): Promise<void> => invoke("settings_restore_backup"),
  dataSummary: (): Promise<DataSummary> => invoke("settings_data_summary"),
  clearPluginCache: (): Promise<{ clearedBytes: number; skippedFiles: number }> =>
    invoke("settings_clear_plugin_cache"),
  shortcuts: (): Promise<ShortcutsSnapshot> => invoke("settings_shortcuts_snapshot"),
};
