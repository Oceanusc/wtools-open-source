import { invoke, listen, listenWindow } from "./index.js";

// Launcher IPC types mirror the JSON emitted by the Rust launcher modules.
type ClipboardKind = "text" | "image" | "file";
export type HistoryFilter = "all" | ClipboardKind | "favorites";
export type ClipboardOperation = "copy" | "paste" | "remove" | "favorite" | "unfavorite" | "drag";

export interface ClipboardTag {
  kind: ClipboardKind;
  label: string;
  files?: string[];
  preview?: string;
}

interface SearchRow {
  selectionKey?: string;
  kind: string;
  title: string;
  detail: string;
  pinnable: boolean;
  pinned: boolean;
  pinOrder: number | null;
  recentOrder: number | null;
  windowMatch: boolean;
  recommendation: boolean;
  recommendationPinned: boolean;
  clipboardShortcut: boolean;
  selectionShortcut: boolean;
  copySelection: boolean;
  shortcut?: string;
  icon?: string;
  history?: {
    deferred: boolean;
    id: string;
    createdAt: number;
    favorite: boolean;
    size: string;
    text?: string;
    files?: string[];
    image?: string;
  };
}

interface SearchRequest {
  page: string;
  requestId: number;
  query: string;
  history: boolean;
  historyFilter: HistoryFilter | null;
}

export interface SearchResponse {
  revision: number;
  rows: SearchRow[];
  input: ClipboardTag | null;
  total: number;
  historyCount: number;
  loading: boolean;
  note: string | null;
  hotkey: string;
}

export interface RowReference {
  revision: number;
  index: number;
}

interface RowIndices {
  revision: number;
  indices: number[];
}

export interface ExecutionOutcome {
  hide: boolean;
  history: boolean;
  openClipboardHistory: boolean;
  refresh: boolean;
  message: string | null;
}

interface ShortcutRequest {
  combination: string;
  revision: number | null;
  index: number | null;
  commandId: string | null;
  copySelection: boolean | null;
}

export interface LauncherPushGroup {
  groupIndex: number;
  featureKey: string;
  featureExplain: string;
  pluginName: string;
  pluginLogo: string | null;
  items: { text: string; title: string | null }[];
}

type RowEvent = [revision: number, index: number];

export interface LauncherEvents {
  "app-update-progress": string;
  "tauri://blur": null;
  "launcher-focus": { recaptured: boolean; wasHidden: boolean };
  "launcher-window-context": null;
  "launcher-pin": RowEvent;
  "launcher-run-as-admin": RowEvent;
  "launcher-set-shortcut": RowEvent;
  "launcher-shortcut-captured": string;
  "launcher-plugin-detail": string;
  "launcher-recent-removed": string | null;
  "launcher-menu-error": string;
  "launcher-recommendations-changed": null;
  "launcher-main-push": [revision: number, group: LauncherPushGroup];
  "launcher-clipboard-item": [...RowEvent, operation: ClipboardOperation];
  "command-options-changed": null;
  "clipboard-history-changed": null;
  "launcher-open-history": null;
  "panel-pin-result": [message: string, error: boolean];
  "catalog-loaded": null;
  "plugins-changed": null;
  "sync-appearance-changed": null;
}

export function listenLauncher<Event extends keyof LauncherEvents>(
  event: Event,
  handler: (payload: LauncherEvents[Event]) => void,
): Promise<() => void> {
  const subscribe = event === "tauri://blur" || event === "launcher-shortcut-captured"
    || event === "app-update-progress" ? listenWindow : listen;
  return subscribe(event, (message: { payload: LauncherEvents[Event] }) => handler(message.payload));
}

export const launcherHost = {
  hide: (onlyIfUnfocused = false): Promise<boolean> => invoke("hide", { onlyIfUnfocused }),
  sleep: (): Promise<boolean> => invoke("launcher_sleep"),
  resize: (height: number): Promise<void> => invoke("resize_launcher", { height }),
  search: (request: SearchRequest): Promise<SearchResponse> => invoke("search", request),
  historyPreview: (request: RowIndices): Promise<NonNullable<SearchRow["history"]>[]> =>
    invoke("history_preview", request),
  rowIcons: (request: RowIndices): Promise<[number, import("../shared/ztools-types").IconSource[] | null][]> =>
    invoke("row_icons", request),
  searchMainPush: (revision: number, enabled: boolean): Promise<void> =>
    invoke("main_push_search", { revision, enabled }),
  executeMainPush: (request: { revision: number; groupIndex: number; optionIndex: number | null }): Promise<boolean> =>
    invoke("main_push_execute", request),
  execute: (request: RowReference & { elevated: boolean }): Promise<ExecutionOutcome> => invoke("execute", request),
  togglePin: (row: RowReference): Promise<boolean> => invoke("toggle_pin", row),
  showRowMenu: (row: RowReference): Promise<void> => invoke("show_pin_menu", row),
  reorderPins: (request: RowIndices): Promise<void> => invoke("reorder_pins", request),
  paste: (): Promise<void> => invoke("paste"),
  clearContext: (): Promise<void> => invoke("clear_context"),
  clearHistory: (filter: HistoryFilter): Promise<boolean> => invoke("clear_history", { filter }),
  clipboardItem: (request: RowIndices & { operation: ClipboardOperation }): Promise<void> =>
    invoke("clipboard_item", request),
  clipboardRetention: (days: number | null): Promise<number> => invoke("clipboard_retention", { days }),
  startupAtLogin: (enabled: boolean | null): Promise<boolean> => invoke("startup_at_login", { enabled }),
  checkAppUpdate: (): Promise<string | null> => invoke("check_app_update"),
  installAppUpdate: (version: string): Promise<void> => invoke("install_app_update", { version }),
  openAppUpdatePage: (): Promise<void> => invoke("open_app_update_page"),
  setShortcut: (request: ShortcutRequest): Promise<string> => invoke("set_shortcut", request),
  setShortcutCapture: (recording: boolean): Promise<void> => invoke("set_shortcut_capture", { recording }),
};
