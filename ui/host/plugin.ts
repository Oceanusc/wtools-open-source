import { invoke } from "./index.js";

interface InstalledPlugin {
  id: string;
  name: string;
  title: string;
  version: string;
  description: string;
  author: string;
  source: string;
  enabled: boolean;
  removable: boolean;
  unavailableReason?: string;
  developmentDir?: string;
  logo?: string;
}

export type MarketCategory = "text" | "productivity" | "system" | "network" | "development" | "media" | "other";

export interface MarketEntry {
  name: string;
  title: string;
  description: string;
  author: string;
  category: MarketCategory;
  version: string;
  minWtoolsVersion: string | null;
  publishedAt: number;
  featured: boolean;
  source: "example" | "market";
  action: "install" | "update" | "open" | "manage" | "unavailable";
  installedId: string | null;
  installedName: string | null;
  installedVersion: string | null;
  logo: string | null;
  reason: string | null;
}

export const pluginHost = {
  list: (): Promise<{ installed: InstalledPlugin[]; note: string | null }> => invoke("plugin_list"),
  marketList: (refresh: boolean): Promise<{ entries: MarketEntry[]; note: string | null }> =>
    invoke("plugin_market_list", { refresh }),
  marketInstall: (name: string, version: string): Promise<InstalledPlugin> =>
    invoke("plugin_market_install", { name, version }),
  installExample: (): Promise<InstalledPlugin> => invoke("plugin_install_example"),
  openPlugin: (id: string): Promise<void> => invoke("plugin_open", { id }),
  setEnabled: (id: string, enabled: boolean): Promise<void> => invoke("plugin_set_enabled", { id, enabled }),
  uninstall: (id: string): Promise<void> => invoke("plugin_uninstall", { id }),
  importPackage: (): Promise<InstalledPlugin | null> => invoke("plugin_import"),
  registerDevelopment: (): Promise<InstalledPlugin | null> => invoke("plugin_development_register"),
  reloadDevelopment: (id: string): Promise<InstalledPlugin> => invoke("plugin_development_reload", { id }),
  exportPackage: (id: string): Promise<boolean> => invoke("plugin_export", { id }),
  mainPush: (id: string, enabled: boolean | null): Promise<{ supported: boolean; enabled: boolean }> =>
    invoke("plugin_main_push", { id, enabled }),
};
