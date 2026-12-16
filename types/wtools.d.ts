export type BinaryData = ArrayBuffer | ArrayBufferView | Blob;
export interface PluginEntry {
  code: string;
  type: "text" | "regex" | "over" | "img" | "files" | "window";
  payload: unknown;
  option?: Record<string, unknown>;
  from?: "main";
}
export interface DatabaseDocument { _id?: string; _rev?: string; [key: string]: unknown }
export interface StoredDocument extends DatabaseDocument { _id: string; _rev: string }
export interface DatabaseResult {
  id: string;
  ok?: true;
  rev?: string;
  error?: true;
  name?: "conflict";
  message?: string;
  code?: string;
}
export interface WToolsError extends Error { code: string }
export interface DatabaseChange {
  scope: "documents" | "storage" | "all";
  operation: "put" | "remove" | "kvSet" | "kvRemove" | "migrate" | "bulkDocs" | "sync";
  id: string | null;
  rev: string | null;
  sequence: number;
  source: string;
}
export interface RuntimeCapabilities {
  apiVersion: string;
  appVersion: string;
  features: string[];
  permissions: Record<"clipboard" | "filesystem" | "network" | "shell", boolean>;
  limits: { childWindows: number; fileBytes: number; databaseBytes: number; messageBytes: number; queuedMessages: number };
}
export interface PluginFeature {
  code: string;
  explain?: string;
  description?: string;
  cmds: (string | Record<string, unknown>)[];
  mainPush?: boolean;
  platform?: string | string[];
}
export interface PluginSchedule {
  code: string;
  label: string;
  trigger: number | { cron: string; startTime?: number; endTime?: number };
}
export interface PluginScheduleStatus extends PluginSchedule {
  enabled: boolean;
  lastRunMinute: number | null;
  inFlight: string | null;
  lastResult: string | null;
  successCount: number;
  failureCount: number;
}
export interface NetworkOptions extends Pick<RequestInit, "method" | "headers" | "body" | "signal"> {
  timeout?: number;
  stream?: boolean;
  onDownloadProgress?: (progress: { received: number; total: number | null }) => void;
}
export interface AsyncDatabase {
  get(id: string): Promise<StoredDocument | null>;
  put(doc: DatabaseDocument): Promise<DatabaseResult>;
  /** 删除已有文档必须携带最新修订号。 */
  remove(doc: StoredDocument): Promise<DatabaseResult>;
  remove(id: string, rev: string): Promise<DatabaseResult>;
  allDocs(filter?: string | string[], options?: { offset?: number; limit?: number }): Promise<StoredDocument[]>;
  /** 按顺序处理，冲突/参数错误按项返回；整个批次一次落盘。删除传 _deleted: true 和最新 _rev。 */
  bulkDocs(docs: (DatabaseDocument & { _deleted?: boolean })[]): Promise<DatabaseResult[]>;
  postAttachment(id: string, data: BinaryData | string, contentType?: string): Promise<DatabaseResult>;
  getAttachment(id: string): Promise<Uint8Array | null>;
  getAttachmentType(id: string): Promise<{ type: string; length: number; md5: string; digest: string } | null>;
  removeAttachment(id: string): Promise<DatabaseResult>;
}
export interface Database {
  onChanged(handler: (change: DatabaseChange) => void | Promise<void>): () => void;
  get(id: string): StoredDocument | null;
  put(doc: DatabaseDocument): DatabaseResult;
  remove(doc: StoredDocument): DatabaseResult;
  remove(id: string, rev: string): DatabaseResult;
  allDocs(filter?: string | string[], options?: { offset?: number; limit?: number }): StoredDocument[];
  bulkDocs(docs: (DatabaseDocument & { _deleted?: boolean })[]): DatabaseResult[];
  /** 手动同步文档和 dbStorage；每次需用户确认，附件和本地文件不包含在内。 */
  sync(resolution?: { revision: string; useRemote: boolean }): Promise<DatabaseSyncResult>;
  promises: AsyncDatabase;
}
export type DatabaseSyncResult = { status: "uploaded" | "downloaded" | "upToDate" | "cancelled" }
  | { status: "conflict"; revision: string };
export interface ScreenPoint { x: number; y: number }
export interface ScreenRect extends ScreenPoint { width: number; height: number }
export interface DisplayInfo {
  /** 当前显示器枚举的 ID；显示器布局变化后重新查询。 */
  id: string;
  name: string;
  bounds: ScreenRect;
  workArea: ScreenRect;
  scaleFactor: number;
  isPrimary: boolean;
}
export interface ScreenImage { bounds: ScreenRect; data: string }
export interface CapturedDisplay extends ScreenImage { id: string; scaleFactor: number }
export interface ScreenColor { hex: string; rgb: { r: number; g: number; b: number }; position: ScreenPoint }
export interface ClipboardFile { name: string; path: string; isFile: boolean; isDirectory: boolean }
export interface AiConnection {
  /** 兼容 OpenAI 的 API 根地址，如 https://example.com/v1；宿主不提供默认模型或密钥。 */
  baseUrl: string;
  apiKey?: string;
  signal?: AbortSignal;
  timeout?: number;
}
export interface AiToolDefinition {
  type: "function";
  function: { name: string; description?: string; parameters: Record<string, unknown> };
}
export interface AiMessage {
  role: "system" | "user" | "assistant" | "tool" | "developer";
  content?: string | null | Record<string, unknown>[];
  tool_call_id?: string;
  tool_calls?: { id: string; type: "function"; function: { name: string; arguments: string } }[];
  [key: string]: unknown;
}
export interface AiOptions extends AiConnection {
  model: string;
  messages: AiMessage[];
  stream?: boolean;
  temperature?: number;
  maxTokens?: number;
  tools?: AiToolDefinition[];
  /** 默认 4，范围 0–8；达到上限仍有工具请求时拒绝。 */
  maxToolRounds?: number;
}
export interface AiResult { content: string; reasoningContent: string; model?: string; usage?: unknown }
export interface PluginToolDefinition { name: string; description: string; inputSchema: Record<string, unknown> }
export interface FileDialogOptions {
  title?: string;
  defaultPath?: string;
  /** openFile 和 openDirectory 不可同时使用；默认选择一个文件。 */
  properties?: ("openFile" | "openDirectory" | "multiSelections")[];
  filters?: { name: string; extensions: string[] }[];
}
export interface FileSystem {
  readFile(path: string): Promise<Uint8Array>;
  readFile(path: string, encoding: "utf8"): Promise<string>;
  /** 默认拒绝覆盖；覆盖已有文件需显式传入 overwrite: true。 */
  writeFile(path: string, data: string | BinaryData, options?: { overwrite?: boolean }): Promise<boolean>;
  mkdir(path: string): Promise<boolean>;
  readDir(path: string): Promise<{ name: string; isFile: boolean; isDirectory: boolean; isSymlink: boolean }[]>;
  stat(path: string): Promise<{ isFile: boolean; isDirectory: boolean; size: number; modifiedAt: number | null }>;
  pickRenameEntries(options?: FileDialogOptions): Promise<string[] | null>;
  getCopiedRenamePaths(): Promise<string[]>;
  inspectRenameEntries(paths: string[]): Promise<RenameInspection>;
  checkRenameBatch(changes: RenameChange[]): Promise<Record<string, string>>;
  executeRenameBatch(changes: RenameChange[]): Promise<RenameResult>;
}
export interface RenameChange { id: string; path: string; identity: string; name: string }
export interface RenameEntry extends RenameChange {
  parent: string;
  directory: boolean;
  size: number | null;
  createdAt: number | null;
  modifiedAt: number | null;
}
export interface RenameInspection { entries: RenameEntry[]; errors: { path: string; message: string }[] }
export type RenameResult = { cancelled: true }
  | { ok: false; issues: Record<string, string> }
  | { ok: false; error: string; remaining: { original: string; current: string }[] }
  | ({ ok: true; moved: { id: string; from: string; to: string; directory: boolean }[] } & RenameInspection);
export interface PluginWindow {
  /** 当前窗口句柄的 id 为 null；子窗口句柄具有宿主生成的 id。 */
  readonly id: string | null;
  show(): Promise<boolean>;
  hide(): Promise<boolean>;
  close(): Promise<boolean>;
  focus(): Promise<boolean>;
  minimize(): Promise<boolean>;
  maximize(): Promise<boolean>;
  unmaximize(): Promise<boolean>;
  center(): Promise<boolean>;
  startDragging(): Promise<boolean>;
  setSize(width: number, height: number): Promise<boolean>;
  setPosition(x: number, y: number): Promise<boolean>;
  setAlwaysOnTop(value: boolean): Promise<boolean>;
  isVisible(): Promise<boolean>;
  getBounds(): Promise<{ x: number; y: number; width: number; height: number }>;
  postMessage(data: unknown): Promise<boolean>;
  whenReady(timeout?: number): Promise<boolean>;
  request(data: unknown, options?: { timeout?: number }): Promise<unknown>;
  onClosed(handler: (event: { id: string }) => void | Promise<void>): () => void;
}
export interface PluginWindowOptions {
  title?: string;
  width?: number;
  height?: number;
  minWidth?: number;
  minHeight?: number;
  resizable?: boolean;
  decorations?: boolean;
  transparent?: boolean;
  alwaysOnTop?: boolean;
}
export interface MainPushResult { text: string; title?: string; [key: string]: unknown }
export interface WTools {
  onPluginReady(handler: () => void | Promise<void>): void;
  onPluginError(handler: (error: WToolsError) => void): () => void;
  onPluginEnter(handler: (entry: PluginEntry) => void): void;
  onPluginOut(handler: (isKill: boolean) => void | Promise<void>): () => void;
  onMainPush(query: (entry: PluginEntry) => MainPushResult[] | { type: "list"; data: MainPushResult[] } | Promise<MainPushResult[] | { type: "list"; data: MainPushResult[] }>, select?: (entry: PluginEntry) => boolean | void | Promise<boolean | void>): void;
  getAppName(): string;
  getAppVersion(): string;
  hasCapability(name: string): boolean;
  getCapabilities(): Promise<RuntimeCapabilities>;
  getPermissions(): Promise<RuntimeCapabilities["permissions"]>;
  isDev(): boolean;
  isWindows(): boolean;
  isMacOS(): boolean;
  isLinux(): boolean;
  isDarkColors(): boolean;
  showNotification(body: string): Promise<void>;
  showSystemNotification(body: string, options?: { featureCode?: string }): Promise<boolean>;
  getFeatures(): Promise<PluginFeature[]>;
  setFeature(feature: PluginFeature): Promise<boolean>;
  removeFeature(code: string): Promise<boolean>;
  requestSchedule(schedule: PluginSchedule): Promise<boolean>;
  getSchedules(): Promise<PluginScheduleStatus[]>;
  removeSchedule(code: string): Promise<boolean>;
  onScheduleTrigger(handler: (task: { code: string; runId: string }) => void | Promise<void>): () => void;
  hideMainWindowPasteText(text: string): Promise<boolean>;
  hideMainWindowPasteImage(image: string | BinaryData | HTMLCanvasElement): Promise<boolean>;
  hideMainWindowPasteFile(paths: string | string[]): Promise<boolean>;
  hideMainWindowTypeString(text: string): Promise<boolean>;
  copyText(text: string): Promise<boolean>;
  copyImage(image: string | BinaryData | HTMLCanvasElement): Promise<boolean>;
  getClipboardImage(): Promise<string | null>;
  copyFile(paths: string | string[]): Promise<boolean>;
  getCopiedFiles(): Promise<ClipboardFile[]>;
  getAllDisplays(): Promise<DisplayInfo[]>;
  getPrimaryDisplay(): Promise<DisplayInfo | null>;
  getCursorScreenPoint(): Promise<ScreenPoint>;
  getDisplayNearestPoint(point: ScreenPoint): Promise<DisplayInfo>;
  getDisplayMatching(rect: ScreenRect): Promise<DisplayInfo>;
  /** 物理桌面坐标转为指定显示器内的 DIP 坐标。 */
  screenToDipPoint(point: ScreenPoint, displayId: string): Promise<ScreenPoint>;
  /** 指定显示器内的 DIP 坐标转为物理桌面坐标。 */
  dipToScreenPoint(point: ScreenPoint, displayId: string): Promise<ScreenPoint>;
  screenToDipRect(rect: ScreenRect, displayId: string): Promise<ScreenRect>;
  dipToScreenRect(rect: ScreenRect, displayId: string): Promise<ScreenRect>;
  captureDisplay(options?: { displayId?: string; delay?: number }): Promise<CapturedDisplay[]>;
  screenCapture(options?: { delay?: number }): Promise<ScreenImage | null>;
  screenColorPick(): Promise<ScreenColor | null>;
  redirect(plugin: string, code: string): Promise<boolean>;
  ai(options: AiOptions, onChunk?: (chunk: { content: string; reasoningContent: string }) => void | Promise<void>): Promise<AiResult>;
  allAiModels(options: AiConnection): Promise<({ id: string; [key: string]: unknown })[]>;
  /** 仅本页注册；被 AI 调用时需同时列入 ai(options).tools，被 MCP 调用时需在清单 tools 声明。 */
  registerTool(name: string, handler: (arguments_: Record<string, unknown>, context: { signal?: AbortSignal }) => unknown | Promise<unknown>): () => void;
  request(url: string | URL, options?: NetworkOptions): Promise<Response>;
  shellOpenExternal(url: string): Promise<boolean>;
  shellShowItemInFolder(path: string): Promise<boolean>;
  getFileIcon(path: string): Promise<string | null>;
  setSubInput(handler: (input: { text: string }) => void, placeholder?: string, isFocus?: boolean): void;
  setSubInputValue(text: string): Promise<boolean>;
  subInputFocus(): boolean;
  subInputBlur(): boolean;
  subInputSelect(): boolean;
  removeSubInput(): Promise<boolean>;
  getPluginLocalDataPath(): Promise<string>;
  getPluginTempPath(): Promise<string>;
  showOpenDialog(options?: FileDialogOptions): Promise<string[] | null>;
  showSaveDialog(options?: Omit<FileDialogOptions, "properties">): Promise<string | null>;
  fs: FileSystem;
  getCurrentWindow(): PluginWindow;
  getWindowType(): "main" | "child";
  createBrowserWindow(url: string, options?: PluginWindowOptions): Promise<PluginWindow>;
  sendToParent(data: unknown): Promise<boolean>;
  requestParent(data: unknown, options?: { timeout?: number }): Promise<unknown>;
  onWindowMessage(handler: (message: { source: string; data: unknown }) => void | Promise<void>): () => void;
  onWindowRequest(handler: (data: unknown, context: { source: string; requestId: string }) => unknown | Promise<unknown>): () => void;
  dbStorage: {
    getItem(key: string): unknown;
    setItem(key: string, value: unknown): void;
    removeItem(key: string): void;
  };
  db: Database;
}
declare global { interface Window { readonly wtools: WTools } }
