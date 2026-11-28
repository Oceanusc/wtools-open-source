import { invoke } from "./index.js";
import type { IconSource } from "../shared/ztools-types";

export interface CommandOptions {
  enabled: boolean;
  aliases: string[];
}

export interface DisplayCommand extends CommandOptions {
  id: string;
  title: string;
  source: string;
  category: string;
  ruleKind: string;
  available: boolean;
  shortcut: string | null;
  shortcutSupported: boolean;
  copySelection: boolean;
  icon?: string;
  iconSources?: IconSource[];
}

export interface CommandCatalog {
  rows: DisplayCommand[];
  page: number;
  pages: number;
  total: number;
  counts: Record<"all" | "app" | "system" | "tool" | "plugin", number>;
  loading: boolean;
}

export interface LocalTool {
  name: string;
  target: string;
  keywords: string[];
  enabled?: boolean;
  [key: string]: unknown;
}

export interface LocalCommandsSnapshot {
  revision: string;
  tools: LocalTool[];
}

interface LocalMutation {
  revision: string;
  index: number | null;
  input: { name: string; target: string; keywords: string[]; enabled: boolean } | null;
}

export const commandsHost = {
  catalog: (request: { query: string; category: string; page: number }): Promise<CommandCatalog> =>
    invoke("command_catalog", request),
  setOptions: (id: string, options: CommandOptions): Promise<void> => invoke("set_command_options", { id, options }),
  local: (mutation: LocalMutation | null = null): Promise<LocalCommandsSnapshot> =>
    invoke("local_command_settings", { mutation }),
  pickTarget: (directory: boolean): Promise<string | null> => invoke("pick_local_command_target", { directory }),
};
