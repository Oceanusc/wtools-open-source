import { invoke, listen } from "./index.js";
import type { ClipboardTag, ExecutionOutcome, RowReference } from "./launcher";
import type { IconSource } from "../shared/ztools-types";

interface PanelConfig {
  enabled: boolean;
  mouseButton: "middle" | "right" | "back" | "forward";
  trigger: "longPress" | "press";
  longPressMs: number;
  blockedApps: string[];
}

interface PanelSnapshot {
  revision: number;
  input: ClipboardTag | null;
  windowLabel: string | null;
  rows: { id: string; name: string; subtitle: string; icon: string | null; iconSources: IconSource[] | null }[];
}

export const panelHost = {
  ready: (): Promise<void> => invoke("super_panel_ready"),
  open: (): Promise<void> => invoke("super_panel_open"),
  close: (): Promise<void> => invoke("super_panel_close"),
  showMain: (): Promise<void> => invoke("super_panel_show_main"),
  snapshot: (pinned: boolean): Promise<PanelSnapshot> => invoke("super_panel_snapshot", { pinned }),
  execute: (row: RowReference): Promise<ExecutionOutcome> => invoke("super_panel_execute", row),
  unpin: (row: RowReference): Promise<void> => invoke("super_panel_unpin", row),
  reorder: (revision: number, keys: string[]): Promise<void> => invoke("super_panel_reorder", { revision, keys }),
  config: (): Promise<PanelConfig> => invoke("super_panel_config"),
  save: (config: PanelConfig): Promise<void> => invoke("super_panel_save", { config }),
  onHidden: (handler: () => void): Promise<() => void> => listen("super-panel-hidden", handler),
  onOpen: (handler: () => void): Promise<() => void> => listen("super-panel-open", handler),
};
