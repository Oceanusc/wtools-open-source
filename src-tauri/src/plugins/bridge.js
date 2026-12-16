(() => {
  "use strict";
  const { appName, version, isDev, firstEnter, windowType = "main", managedEvents = false, features = [] } = __WTOOLS_BOOTSTRAP_JSON__;
  let pending = firstEnter;
  let active = null;
  let ready = false;
  let domReady = document.readyState !== "loading";
  let initializationStarted = false;
  let readyRegistrationClosed = false;
  let alive = true;
  let hidden = false;
  let closing = false;
  const pageToken = crypto.randomUUID();
  const readyHandlers = [];
  const outHandlers = new Set();
  const errorHandlers = new Set();
  const messageHandlers = new Set();
  const databaseHandlers = new Set();
  const incomingEvents = [];
  const closedHandlers = new Map();
  const closedWindows = new Set();
  const pendingRequests = new Map();
  const toolJobs = new Map();
  let requestHandler = null;
  let scheduleHandler = null;
  let enterHandler = null;
  let subInput = null;
  let notification = null;
  let notificationTimer;
  let pushQuery = null;
  let pushSelect = null;
  const seenPushRequests = new Set();
  const storage = "wtools:kv:";
  const docs = "wtools:doc:";
  let databaseMigrated = false;
  let databaseMigration;
  function apiError(code, message, name = "Error") {
    const error = new Error(message);
    error.name = name;
    error.code = code;
    return error;
  }
  function reportPluginError(error) {
    if (!error?.code) error = apiError("ERR_CALLBACK_FAILED", error?.message || String(error));
    if (errorHandlers.size) {
      for (const handler of errorHandlers) {
        try { handler(error); } catch (failure) { globalThis.reportError?.(failure); }
      }
    } else if (globalThis.reportError) globalThis.reportError(error);
  }
  function subscribe(handlers, handler) {
    if (typeof handler !== "function") throw apiError("ERR_INVALID_ARGUMENT", "handler 必须是函数", "TypeError");
    handlers.add(handler);
    return () => handlers.delete(handler);
  }
  function invokeHandlers(handlers, value) {
    for (const handler of handlers) Promise.resolve().then(() => handler(value)).catch(reportPluginError);
  }
  function protocolValue(status, result) {
    if (status < 200 || status >= 300 || !result || !Object.hasOwn(result, "value")) {
      throw apiError(result?.code || (status === 403 ? "ERR_PERMISSION_DENIED" : "ERR_OPERATION_FAILED"), result?.error || "宿主操作失败", result?.name || (status === 403 ? "NotAllowedError" : "Error"));
    }
    return result.value;
  }
  async function hostRequest(route, request) {
    let body;
    try { body = JSON.stringify(request); }
    catch { throw apiError("ERR_INVALID_ARGUMENT", "请求数据必须可 JSON 序列化", "TypeError"); }
    let response;
    try {
      response = await fetch("/_wtools/" + route, { method: "POST", headers: { "Content-Type": "application/json" }, body });
    } catch { throw apiError("ERR_NETWORK", "无法连接插件宿主"); }
    let result;
    try { result = await response.json(); }
    catch { throw apiError("ERR_INVALID_RESPONSE", "宿主返回了无效响应"); }
    return protocolValue(response.status, result);
  }
  function databaseSync(request) {
    const xhr = new XMLHttpRequest();
    xhr.open("POST", "/_wtools/database", false);
    xhr.setRequestHeader("Content-Type", "application/json");
    let body;
    try { body = JSON.stringify(request); } catch { throw apiError("ERR_INVALID_ARGUMENT", "数据库请求必须可 JSON 序列化"); }
    try { xhr.send(body); } catch { throw apiError("ERR_NETWORK", "无法连接插件数据库"); }
    let result;
    try { result = JSON.parse(xhr.responseText); } catch { throw apiError("ERR_INVALID_RESPONSE", "数据库响应无效"); }
    return protocolValue(xhr.status, result);
  }
  function legacyRecords() {
    const documents = Object.create(null);
    const values = Object.create(null);
    try {
      for (const key of Object.keys(localStorage)) {
        if (key.startsWith(docs)) documents[key.slice(docs.length)] = JSON.parse(localStorage.getItem(key));
        else if (key.startsWith(storage)) values[key.slice(storage.length)] = JSON.parse(localStorage.getItem(key));
      }
    } catch { throw apiError("ERR_DATA_CORRUPT", "旧插件存储无法读取，原始数据已保留"); }
    return { op: "migrate", documents, values };
  }
  function ensureDatabase() {
    if (databaseMigrated) return;
    if (!databaseSync({ op: "migrationState" })) databaseSync(legacyRecords());
    databaseMigrated = true;
  }
  function databaseCall(request) {
    ensureDatabase();
    return databaseSync(request);
  }
  async function migrateDatabase() {
    const migrated = await hostRequest("database", { op: "migrationState" });
    if (!migrated && !databaseMigrated) await hostRequest("database", legacyRecords());
    databaseMigrated = true;
  }
  function ensureDatabaseAsync() {
    if (databaseMigrated) return;
    // Concurrent first reads share one migration. Let a later request retry on failure.
    databaseMigration ??= migrateDatabase().finally(() => { databaseMigration = undefined; });
    return databaseMigration;
  }
  async function databaseAsync(request) {
    if (!databaseMigrated) await ensureDatabaseAsync();
    return hostRequest("database", request);
  }
  const flush = () => {
    if (!ready || !enterHandler || pending === null) return;
    const event = pending;
    pending = null;
    active = event;
    Promise.resolve().then(() => enterHandler(event)).catch(reportPluginError);
  };
  function onPluginEnter(handler) {
    if (typeof handler !== "function") return;
    enterHandler = handler;
    if (pending === null && active !== null) pending = active;
    queueMicrotask(flush);
  }
  const pageRegistered = managedEvents ? hostRequest("runtime", { op: "loading", token: pageToken, started: performance.timeOrigin }) : Promise.resolve();
  // Register a rejection handler immediately; initialization still observes the original promise.
  pageRegistered.catch(() => {});
  async function initialize() {
    if (!domReady || initializationStarted) return;
    initializationStarted = true;
    try {
      await pageRegistered;
      while (readyHandlers.length) await readyHandlers.shift()();
      readyRegistrationClosed = true;
      if (!alive) return;
      if (managedEvents) await hostRequest("runtime", { op: "ready", token: pageToken });
      ready = true;
      for (const event of incomingEvents.splice(0)) receiveHostEvent(event);
      flush();
    } catch (error) {
      if (!alive) return;
      if (managedEvents) hostRequest("runtime", { op: "failed", token: pageToken }).catch(() => {});
      reportPluginError(error?.code ? error : apiError("ERR_INITIALIZATION_FAILED", error?.message || "插件初始化失败"));
    }
  }
  function onPluginReady(handler) {
    if (typeof handler !== "function") throw apiError("ERR_INVALID_ARGUMENT", "handler 必须是函数");
    if (readyRegistrationClosed) Promise.resolve().then(handler).catch(reportPluginError);
    else readyHandlers.push(handler);
  }
  function lifecycle(kind) {
    if (kind === "show") { hidden = false; return; }
    if (kind === "hide" && !hidden && !closing) {
      hidden = true;
      invokeHandlers(outHandlers, false);
    } else if (kind === "close" && !closing) {
      closing = true;
      for (const controller of toolJobs.values()) controller.abort(apiError("ERR_WINDOW_CLOSED", "工具页面正在关闭"));
      toolJobs.clear();
      // Closing callbacks are best effort; synchronous saves can finish before destruction.
      for (const handler of outHandlers) {
        try { Promise.resolve(handler(true)).catch(reportPluginError); } catch (error) { reportPluginError(error); }
      }
      rejectRequests(null, apiError("ERR_WINDOW_CLOSED", "当前窗口正在关闭"));
    }
  }
  document.addEventListener("visibilitychange", () => lifecycle(document.hidden ? "hide" : "show"));
  window.addEventListener("pagehide", () => {
    alive = false;
    lifecycle("close");
    rejectRequests(null, apiError("ERR_PAGE_RELOADED", "页面已卸载"));
  });
  document.addEventListener("DOMContentLoaded", () => {
    domReady = true;
    mountSubInput();
    mountNotification();
    initialize();
  }, { once: true });
  if (domReady) queueMicrotask(initialize);

  const db = {
    onChanged: (handler) => subscribe(databaseHandlers, handler),
    get: (id) => databaseCall({ op: "get", id }),
    put: (doc) => databaseCall({ op: "put", doc }),
    remove: (doc, rev) => databaseCall({ op: "remove", id: typeof doc === "string" ? doc : doc?._id, rev: typeof doc === "string" ? rev : doc?._rev }),
    allDocs: (filter, options) => databaseCall({ op: "allDocs", filter, options }),
    bulkDocs: (docs) => databaseCall({ op: "bulkDocs", docs }),
    sync: async (resolution) => {
      await ensureDatabaseAsync();
      return hostRequest("database-sync", { token: pageToken, resolution });
    },
  };
  const attachment = async (operation, id, fields = {}) => {
    const response = await fetch("/_wtools/attachments", {
      method: "POST",
      headers: { "Content-Type": "application/json" },
      body: JSON.stringify({ operation, id: String(id), ...fields }),
    });
    const result = await response.json().catch(() => null);
    if (!response.ok) throw apiError(result?.code || (response.status === 403 ? "ERR_PERMISSION_DENIED" : "ERR_OPERATION_FAILED"), result?.error || "无法处理插件附件");
    return result;
  };
  const encodeAttachment = async (input) => {
    const max = 8 * 1024 * 1024;
    if (typeof input === "string") {
      const data = input.replace(/^data:[^,]*;base64,/i, "");
      if (data.length > Math.ceil(max / 3) * 4) throw new RangeError("单个附件最多 8 MiB");
      return data;
    }
    if (input instanceof Blob && input.size > max) throw new RangeError("单个附件最多 8 MiB");
    const bytes = input instanceof Blob ? new Uint8Array(await input.arrayBuffer())
      : input instanceof ArrayBuffer ? new Uint8Array(input)
        : ArrayBuffer.isView(input) ? new Uint8Array(input.buffer, input.byteOffset, input.byteLength) : null;
    if (!bytes) throw new TypeError("附件需要 Base64 或二进制数据");
    if (bytes.length > max) throw new RangeError("单个附件最多 8 MiB");
    let encoded = "";
    for (let offset = 0; offset < bytes.length; offset += 24_576) {
      encoded += btoa(String.fromCharCode(...bytes.subarray(offset, offset + 24_576)));
    }
    return encoded;
  };
  db.promises = Object.freeze({
    get: (id) => databaseAsync({ op: "get", id }),
    put: (doc) => databaseAsync({ op: "put", doc }),
    remove: (doc, rev) => databaseAsync({ op: "remove", id: typeof doc === "string" ? doc : doc?._id, rev: typeof doc === "string" ? rev : doc?._rev }),
    allDocs: (filter, options) => databaseAsync({ op: "allDocs", filter, options }),
    bulkDocs: (docs) => databaseAsync({ op: "bulkDocs", docs }),
    postAttachment: async (id, data, type = "application/octet-stream") => attachment("post", id, {
      data: await encodeAttachment(data), contentType: type,
    }),
    getAttachment: async (id) => {
      const encoded = await attachment("get", id);
      return encoded === null ? null : Uint8Array.from(atob(encoded), (character) => character.charCodeAt(0));
    },
    getAttachmentType: (id) => attachment("type", id),
    removeAttachment: (id) => attachment("remove", id),
  });
  const dbStorage = Object.freeze({
    getItem: (key) => databaseCall({ op: "kvGet", id: String(key) }),
    setItem: (key, value) => { databaseCall(value === undefined ? { op: "kvRemove", id: String(key) } : { op: "kvSet", id: String(key), value }); },
    removeItem: (key) => { databaseCall({ op: "kvRemove", id: String(key) }); },
  });
  async function binaryBase64(input, limit) {
    if (input instanceof Blob && input.size > limit) throw apiError("ERR_LIMIT_EXCEEDED", "二进制数据超过大小上限", "RangeError");
    const bytes = input instanceof Blob ? new Uint8Array(await input.arrayBuffer())
      : input instanceof ArrayBuffer ? new Uint8Array(input)
        : ArrayBuffer.isView(input) ? new Uint8Array(input.buffer, input.byteOffset, input.byteLength) : null;
    if (!bytes) throw apiError("ERR_INVALID_ARGUMENT", "请提供 Blob、ArrayBuffer 或类型化数组", "TypeError");
    if (bytes.length > limit) throw apiError("ERR_LIMIT_EXCEEDED", "二进制数据超过大小上限", "RangeError");
    let encoded = "";
    for (let offset = 0; offset < bytes.length; offset += 24_576) encoded += btoa(String.fromCharCode(...bytes.subarray(offset, offset + 24_576)));
    return encoded;
  }
  const fileSystem = Object.freeze({
    readFile: async (path, encoding) => {
      if (encoding !== undefined && encoding !== "utf8") throw apiError("ERR_INVALID_ARGUMENT", "encoding 仅支持 utf8", "TypeError");
      const encoded = await hostRequest("files", { op: "readFile", path });
      const bytes = Uint8Array.from(atob(encoded), (character) => character.charCodeAt(0));
      try { return encoding === "utf8" ? new TextDecoder("utf-8", { fatal: true }).decode(bytes) : bytes; }
      catch { throw apiError("ERR_INVALID_ENCODING", "文件不是有效的 UTF-8 文本"); }
    },
    writeFile: async (path, data, options = {}) => hostRequest("files", {
      op: "writeFile", path, overwrite: options.overwrite === true,
      data: await binaryBase64(typeof data === "string" ? new TextEncoder().encode(data) : data, 16 * 1024 * 1024),
    }),
    mkdir: (path) => hostRequest("files", { op: "mkdir", path }),
    readDir: (path) => hostRequest("files", { op: "readDir", path }),
    stat: (path) => hostRequest("files", { op: "stat", path }),
    pickRenameEntries: (options = {}) => hostRequest("files", { op: "renameDialog", options }),
    getCopiedRenamePaths: () => hostRequest("file-clipboard", { op: "readForRename" }),
    inspectRenameEntries: (paths) => hostRequest("files", { op: "renameInspect", paths }),
    checkRenameBatch: (changes) => hostRequest("files", { op: "renameCheck", changes }),
    executeRenameBatch: (changes) => hostRequest("files", { op: "renameExecute", changes }),
  });
  async function copyImage(input) {
    if (input instanceof HTMLCanvasElement) input = input.toDataURL("image/png");
    const data = typeof input === "string" ? input : "data:image/png;base64," + await binaryBase64(input, 24 * 1024 * 1024);
    return hostRequest("image-clipboard", { op: "write", data });
  }
  async function pasteImage(input) {
    if (input instanceof HTMLCanvasElement) input = input.toDataURL("image/png");
    const data = typeof input === "string" ? input : "data:image/png;base64," + await binaryBase64(input, 24 * 1024 * 1024);
    return hostRequest("paste", { type: "image", data });
  }
  function rejectRequests(target, error) {
    for (const [id, request] of pendingRequests) {
      if (target === null || request.target === target) {
        clearTimeout(request.timer);
        pendingRequests.delete(id);
        request.reject(error);
      }
    }
  }
  function requestWindow(target, data, options = {}) {
    if (!options || typeof options !== "object" || Array.isArray(options)) return Promise.reject(apiError("ERR_INVALID_ARGUMENT", "请求选项必须是对象"));
    const { timeout = 15_000 } = options;
    if (!Number.isInteger(timeout) || timeout < 1 || timeout > 30_000) return Promise.reject(apiError("ERR_INVALID_ARGUMENT", "timeout 须为 1–30000 毫秒"));
    if (closing) return Promise.reject(apiError("ERR_WINDOW_CLOSED", "当前窗口正在关闭"));
    if (pendingRequests.size >= 64) return Promise.reject(apiError("ERR_LIMIT_EXCEEDED", "最多保留 64 个在途窗口请求"));
    const id = crypto.randomUUID();
    return new Promise((resolve, reject) => {
      const timer = setTimeout(() => {
        pendingRequests.delete(id);
        reject(apiError("ERR_TIMEOUT", "窗口请求超时", "TimeoutError"));
      }, timeout);
      pendingRequests.set(id, { target, resolve, reject, timer });
      hostRequest("window", { op: "message", target, data, kind: "request", requestId: id }).catch((error) => {
        const pending = pendingRequests.get(id);
        if (pending) { clearTimeout(timer); pendingRequests.delete(id); reject(error); }
      });
    });
  }
  function receiveHostEvent(event) {
    if (!ready) {
      if (incomingEvents.length < 128) incomingEvents.push(event);
      return;
    }
    if (event.type === "toolCancel") {
      toolJobs.get(event.id)?.abort(apiError("ERR_ABORTED", "宿主已取消工具请求"));
      return;
    }
    if (event.type === "toolCall") {
      const controller = new AbortController();
      if (toolJobs.has(event.id)) return;
      toolJobs.set(event.id, controller);
      (async () => {
        try {
          const result = await aiService.invokeTool(event.name, event.arguments, { signal: controller.signal });
          const encoded = JSON.stringify(result ?? null);
          if (new TextEncoder().encode(encoded).length > 120 * 1024) throw apiError("ERR_LIMIT_EXCEEDED", "MCP 工具结果超过 120 KiB");
          await hostRequest("tools", { id: event.id, token: pageToken, result: JSON.parse(encoded) });
        } catch (error) {
          if (!controller.signal.aborted && alive) await hostRequest("tools", { id: event.id, token: pageToken, error: String(error?.message || error).slice(0, 2048) });
        } finally { toolJobs.delete(event.id); }
      })().catch((error) => { if (alive && !controller.signal.aborted) reportPluginError(error); });
      return;
    }
    if (event.type === "databaseChanged") {
      invokeHandlers(databaseHandlers, event.change);
      return;
    }
    if (event.type === "scheduleTrigger") {
      Promise.resolve().then(() => {
        if (!scheduleHandler) throw apiError("ERR_NOT_SUPPORTED", "插件没有注册定时任务处理器");
        return scheduleHandler({ code: event.code, runId: event.runId });
      }).then(() => hostRequest("plugin-schedules", { op:"complete", runId:event.runId, success:true }),
        (error) => hostRequest("plugin-schedules", { op:"complete", runId:event.runId, success:false, error:String(error?.message || error).slice(0,1000) }))
        .catch((error) => { if (alive) reportPluginError(error); });
      return;
    }
    if (event.type === "windowClosed" || event.type === "windowReloaded") {
      rejectRequests(event.id, apiError(event.type === "windowClosed" ? "ERR_WINDOW_CLOSED" : "ERR_PAGE_RELOADED", "目标窗口已关闭或重新加载"));
      if (event.type === "windowClosed") {
        closedWindows.add(event.id);
        if (closedWindows.size > 128) closedWindows.delete(closedWindows.values().next().value);
        invokeHandlers(closedHandlers.get(event.id) || [], { id: event.id });
        closedHandlers.delete(event.id);
      }
      return;
    }
    if (event.type !== "windowMessage") return;
    if (event.kind === "event") {
      invokeHandlers(messageHandlers, { source: event.source, data: event.data });
    } else if (event.kind === "response") {
      const pending = pendingRequests.get(event.requestId);
      if (!pending || (pending.target !== "parent" && pending.target !== undefined && pending.target !== event.source)) return;
      clearTimeout(pending.timer);
      pendingRequests.delete(event.requestId);
      if (event.failure) pending.reject(apiError(event.failure.code || "ERR_REMOTE", event.failure.message || "窗口请求处理失败"));
      else pending.resolve(event.data);
    } else if (event.kind === "request") {
      Promise.resolve().then(() => {
        if (!requestHandler) throw apiError("ERR_NOT_SUPPORTED", "目标窗口未注册请求处理器");
        return requestHandler(event.data, { source: event.source, requestId: event.requestId });
      }).then((data) => hostRequest("window", { op: "message", target: event.source, kind: "response", requestId: event.requestId, data }),
        (error) => hostRequest("window", { op: "message", target: event.source, kind: "response", requestId: event.requestId,
          failure: { code: error?.code || "ERR_REMOTE", message: String(error?.message || error).slice(0, 2048) } }))
        .catch(reportPluginError);
    }
  }
  function windowHandle(target) {
    const call = (op, args = {}) => hostRequest("window", { op, ...args, target });
    return Object.freeze({
      id: target ?? null,
      show: () => call("show"), hide: () => call("hide"), close: () => call("close"), focus: () => call("focus"),
      minimize: () => call("minimize"), maximize: () => call("maximize"), unmaximize: () => call("unmaximize"),
      center: () => call("center"), startDragging: () => call("startDragging"),
      setSize: (width, height) => call("setSize", { width, height }),
      setPosition: (x, y) => call("setPosition", { x, y }),
      setAlwaysOnTop: (value) => call("setAlwaysOnTop", { value }),
      isVisible: () => call("isVisible"), getBounds: () => call("getBounds"),
      postMessage: (data) => call("message", { data }),
      whenReady: (timeout = 15_000) => {
        if (!Number.isInteger(timeout) || timeout < 1 || timeout > 30_000) return Promise.reject(apiError("ERR_INVALID_ARGUMENT", "timeout 须为 1–30000 毫秒"));
        return call("waitReady", { timeout });
      },
      request: (data, options) => requestWindow(target, data, options),
      onClosed: (handler) => {
        if (target === undefined) throw apiError("ERR_INVALID_ARGUMENT", "当前窗口请使用 onPluginOut 监听关闭");
        if (closedWindows.has(target)) {
          if (typeof handler !== "function") throw apiError("ERR_INVALID_ARGUMENT", "handler 必须是函数");
          queueMicrotask(() => invokeHandlers([handler], { id: target }));
          return () => {};
        }
        if (!closedHandlers.has(target)) closedHandlers.set(target, new Set());
        return subscribe(closedHandlers.get(target), handler);
      },
    });
  }
  const clipboard = async (value) => {
    const response = await fetch("/_wtools/clipboard", {
      method: "POST",
      headers: { "Content-Type": "application/json" },
      body: JSON.stringify(String(value)),
    });
    const result = await response.json();
    if (response.status === 403) {
      throw apiError("ERR_PERMISSION_DENIED", result.error || "插件未获剪贴板权限", "NotAllowedError");
    }
    if (!response.ok) return false;
    return result.copied === true;
  };

  function styledContainer(content, css) {
    const container = document.createElement("div");
    const shadow = container.attachShadow({ mode: "open" });
    const style = document.createElement("style");
    style.textContent = css;
    shadow.append(style, content);
    return container;
  }

  function createSubInput(onChange) {
    const input = document.createElement("input");
    input.type = "text";
    const container = styledContainer(input, `
      :host { display: block; position: sticky; top: 0; z-index: 1; color-scheme: light dark; }
      input { display: block; box-sizing: border-box; width: 100%; padding: 8px 10px;
        border: 1px solid GrayText; border-radius: 6px; background: Canvas; color: CanvasText; font: inherit; }
      input:focus-visible { outline: 2px solid Highlight; outline-offset: -2px; }
    `);
    const control = { container, input, onChange, focusOnMount: false };
    input.addEventListener("input", () => {
      if (subInput === control) control.onChange({ text: input.value });
    });
    return control;
  }

  function mountSubInput() {
    if (!subInput || !document.body || subInput.container.isConnected) return;
    document.body.prepend(subInput.container);
    if (subInput.focusOnMount) focusSubInput();
  }

  function setSubInput(onChange, placeholder = "", isFocus = true) {
    if (typeof onChange !== "function") return;
    const control = subInput ??= createSubInput(onChange);
    control.onChange = onChange;
    control.input.placeholder = String(placeholder ?? "");
    control.input.setAttribute("aria-label", control.input.placeholder || "插件输入");
    control.focusOnMount = false;
    mountSubInput();
    if (isFocus) focusSubInput();
  }

  function focusSubInput() {
    if (!subInput) return false;
    subInput.focusOnMount = !subInput.container.isConnected;
    if (!subInput.focusOnMount) subInput.input.focus();
    return true;
  }

  async function setSubInputValue(text) {
    const control = subInput;
    if (!control) return false;
    control.input.value = String(text ?? "");
    const value = control.input.value;
    focusSubInput();
    queueMicrotask(() => {
      if (subInput === control) control.onChange({ text: value });
    });
    return true;
  }

  function mountNotification() {
    if (!notification || !document.body) return;
    const { container, message, body } = notification;
    if (!container.isConnected) document.body.append(container);
    message.textContent = body;
    clearTimeout(notificationTimer);
    notificationTimer = setTimeout(() => {
      container.remove();
      notification = null;
    }, 4500);
  }

  async function showNotification(body) {
    if (typeof body !== "string" || !body.trim()) return;
    if (!notification) {
      const message = document.createElement("div");
      message.setAttribute("role", "status");
      const container = styledContainer(message, `
        :host { position: fixed; inset-inline: 12px; bottom: 12px; z-index: 10;
          pointer-events: none; color-scheme: light dark; }
        div { box-sizing: border-box; width: fit-content; max-width: min(32rem, 100%);
          margin: 0 auto; padding: 8px 12px; border: 1px solid GrayText; border-radius: 8px;
          background: Canvas; color: CanvasText; font: 14px system-ui; overflow-wrap: anywhere; }
      `);
      notification = { container, message, body };
    } else {
      notification.body = body;
    }
    mountNotification();
  }

  async function shellOpenExternal(url) {
    if (typeof url !== "string") throw new TypeError("外链地址必须是字符串。");
    const response = await fetch("/_wtools/open-external", {
      method: "POST",
      headers: { "Content-Type": "application/json" },
      body: JSON.stringify({ url }),
    });
    const result = await response.json().catch(() => null);
    if (!response.ok || !result?.opened) throw apiError(result?.code || (response.status === 403 ? "ERR_PERMISSION_DENIED" : "ERR_OPERATION_FAILED"), result?.error || "无法打开外链。");
    return true;
  }

  async function fileRequest(route, path) {
    if (typeof path !== "string" || !path.trim()) throw new TypeError("文件路径必须是非空字符串。");
    const response = await fetch(route, {
      method: "POST",
      headers: { "Content-Type": "application/json" },
      body: JSON.stringify({ path }),
    });
    const result = await response.json().catch(() => null);
    if (!response.ok || !result) throw apiError(result?.code || (response.status === 403 ? "ERR_PERMISSION_DENIED" : "ERR_OPERATION_FAILED"), result?.error || "文件操作失败。");
    return result;
  }

  const pendingFileIcons = new Map();
  async function getFileIcon(path) {
    if (!pendingFileIcons.has(path)) {
      const pending = fileRequest("/_wtools/file-icon", path)
        .then((result) => result.icon)
        .finally(() => pendingFileIcons.delete(path));
      pendingFileIcons.set(path, pending);
    }
    return pendingFileIcons.get(path);
  }

  async function shellShowItemInFolder(path) {
    const result = await fileRequest("/_wtools/show-item-in-folder", path);
    return result.shown === true;
  }

  async function streamRequest(request, id, body, encoded, onProgress) {
    const signal = request.signal;
    let finished = false;
    let controller;
    let received = 0;
    const cancelled = () => signal.reason ?? apiError("ERR_ABORTED", "网络请求已取消", "AbortError");
    const cleanup = () => { finished = true; signal.removeEventListener("abort", abort); };
    const cancel = () => hostRequest("network-stream/cancel", { id }).catch(() => {});
    const abort = () => {
      if (finished) return;
      cleanup(); cancel();
      if (controller) controller.error(cancelled());
    };
    const read = async () => {
      if (signal.aborted) throw cancelled();
      const packet = await hostRequest("network-stream/read", { id });
      if (signal.aborted) throw cancelled();
      if (packet.failure) throw apiError(packet.failure.code || "ERR_NETWORK", packet.failure.message || "流式读取失败");
      return packet;
    };
    try {
      await pageRegistered;
      if (signal.aborted) throw cancelled();
      signal.addEventListener("abort", abort, {once:true});
      const started = await fetch("/_wtools/network-stream/start", {
        method:"POST", headers:{"X-WTools-Request":btoa(encoded), "X-WTools-Page":pageToken}, body,
      });
      protocolValue(started.status, await started.json());
      if (signal.aborted) throw cancelled();
      let first;
      do { first = await read(); } while (!first.metadata && !first.done);
      if (!first.metadata) throw apiError("ERR_INVALID_RESPONSE", "流式响应缺少元数据");
      const metadata = first.metadata;
      const empty = request.method === "HEAD" || [204,205,304].includes(metadata.status);
      const stream = empty ? null : new ReadableStream({
        start(value) { controller = value; },
        async pull(value) {
          if (finished) return;
          try {
            let packet = first; first = null;
            while (!packet?.chunk && !packet?.done) packet = await read();
            if (finished) return;
            if (packet.chunk) {
              const bytes = Uint8Array.from(atob(packet.chunk), (character) => character.charCodeAt(0));
              received += bytes.length; value.enqueue(bytes);
              if (onProgress) { try { Promise.resolve(onProgress({ received, total:metadata.total ?? null })).catch(reportPluginError); } catch (error) { reportPluginError(error); } }
            }
            if (packet.done) { cleanup(); value.close(); }
          } catch (error) { if (!finished) { cleanup(); cancel(); value.error(error); } }
        },
        cancel() { cleanup(); return cancel(); },
      });
      if (empty) { cleanup(); await cancel(); }
      const response = new Response(stream, {status:metadata.status,statusText:metadata.statusText,headers:metadata.headers});
      Object.defineProperty(response,"url",{value:metadata.url});
      return response;
    } catch (error) { cleanup(); await cancel(); throw error; }
  }

  async function networkRequest(url, options = {}) {
    if (!options || typeof options !== "object" || Array.isArray(options)) {
      throw new TypeError("网络请求选项必须是对象。");
    }
    const supported = new Set(["method", "headers", "body", "signal", "timeout", "stream", "onDownloadProgress"]);
    if (Object.keys(options).some((key) => !supported.has(key))) {
      throw new TypeError("不支持的网络请求选项。");
    }
    const { timeout = 30_000, stream = false, onDownloadProgress, ...init } = options;
    if (typeof stream !== "boolean" || (onDownloadProgress !== undefined && typeof onDownloadProgress !== "function")) throw apiError("ERR_INVALID_ARGUMENT", "stream 须为布尔值，onDownloadProgress 须为函数");
    if (onDownloadProgress && !stream) throw apiError("ERR_INVALID_ARGUMENT", "下载进度回调需要 stream: true");
    if (!Number.isInteger(timeout) || timeout < 1 || timeout > 120_000) {
      throw new RangeError("timeout 必须是 1–120000 之间的整数毫秒。");
    }
    if (typeof url !== "string" && !(url instanceof URL)) throw new TypeError("请求地址必须是字符串或 URL。");
    const target = new URL(url);
    if (!/^https?:$/.test(target.protocol) || target.username || target.password) {
      throw new TypeError("仅支持不含账号密码的 HTTP / HTTPS 地址。");
    }
    target.hash = "";
    const request = new Request(target.href, init);
    const signal = request.signal;
    const checkAbort = () => {
      if (signal.aborted) throw signal.reason ?? new DOMException("网络请求已取消。", "AbortError");
    };
    checkAbort();
    const body = request.body === null ? undefined : await request.arrayBuffer();
    checkAbort();
    if ((body?.byteLength ?? 0) > 16 * 1024 * 1024) throw new RangeError("请求正文最多 16 MiB。");
    const id = crypto.randomUUID();
    const bytes = new TextEncoder().encode(JSON.stringify({
      id, url: request.url, method: request.method, headers: [...request.headers], timeout,
    }));
    if (bytes.length > 32 * 1024) throw new RangeError("网络请求参数过大。");
    let encoded = "";
    for (let offset = 0; offset < bytes.length; offset += 24_576) {
      encoded += String.fromCharCode(...bytes.subarray(offset, offset + 24_576));
    }
    if (stream) return streamRequest(request, id, body, encoded, onDownloadProgress);
    const cancel = () => {
      fetch("/_wtools/network-cancel", {
        method: "POST", headers: { "Content-Type": "application/json" },
        body: JSON.stringify({ id }), keepalive: true,
      }).catch(() => {});
    };
    await pageRegistered;
    checkAbort();
    signal.addEventListener("abort", cancel, { once: true });
    try {
      checkAbort();
      const response = await fetch("/_wtools/network-request", {
        method: "POST", headers: { "X-WTools-Request": btoa(encoded), "X-WTools-Page": pageToken }, body, signal,
      });
      if (!response.ok) {
        const failure = await response.json().catch(() => null);
        const message = failure?.error || "无法完成网络请求。";
        if (failure?.name === "AbortError" || failure?.name === "TimeoutError") {
          throw new DOMException(message, failure.name);
        }
        if (failure?.name === "RangeError") throw new RangeError(message);
        throw new TypeError(message);
      }
      const metadata = response.headers.get("x-wtools-response");
      if (!metadata) throw new TypeError("宿主未返回网络响应信息，请升级配套 WTools。");
      const result = JSON.parse(new TextDecoder().decode(Uint8Array.from(atob(metadata), (character) => character.charCodeAt(0))));
      const data = await response.arrayBuffer();
      checkAbort();
      const empty = request.method === "HEAD" || [204, 205, 304].includes(result.status);
      const output = new Response(empty ? null : data, {
        status: result.status, statusText: result.statusText, headers: result.headers,
      });
      Object.defineProperties(output, {
        url: { value: result.url },
        redirected: { value: result.url !== request.url },
      });
      return output;
    } finally {
      signal.removeEventListener("abort", cancel);
    }
  }

  // Keep external documents out of the privileged plugin WebView.
  document.addEventListener("click", (event) => {
    if (!event.isTrusted || event.defaultPrevented || event.button !== 0) return;
    const link = event.composedPath().find((node) => node instanceof HTMLAnchorElement);
    if (!link || link.hasAttribute("download")) return;
    let url;
    try { url = new URL(link.href, location.href); }
    catch { return; }
    if (!/^https?:$/.test(url.protocol) || url.origin === location.origin) return;
    event.preventDefault();
    shellOpenExternal(url.href).catch((error) => showNotification(error.message));
  });

  const aiService = __WTOOLS_AI_FACTORY__({ request: networkRequest, apiError, isAlive: () => alive && !closing });

  async function screenRequest(op, options = {}) {
    if (!options || typeof options !== "object" || Array.isArray(options) || Object.keys(options).some((key) => !["delay", "displayId"].includes(key))) {
      throw apiError("ERR_INVALID_ARGUMENT", "屏幕选项仅支持 delay 和 displayId");
    }
    await pageRegistered;
    return hostRequest("screen", { ...options, op, token: pageToken });
  }
  function point(value) {
    if (!value || !Number.isFinite(value.x) || !Number.isFinite(value.y)) throw apiError("ERR_INVALID_ARGUMENT", "坐标须包含有限的 x 和 y");
    return value;
  }
  function nearestDisplay(displays, value) {
    point(value);
    if (!displays.length) throw apiError("ERR_NOT_FOUND", "没有可用显示器");
    const distance = ({ bounds }) => Math.max(bounds.x - value.x, 0, value.x - bounds.x - bounds.width) ** 2
      + Math.max(bounds.y - value.y, 0, value.y - bounds.y - bounds.height) ** 2;
    return displays.reduce((nearest, display) => distance(display) < distance(nearest) ? display : nearest);
  }
  async function convertScreenPoint(value, displayId, toDip) {
    point(value);
    const displays = await screenRequest("displays");
    const display = displays.find((display) => display.id === displayId);
    if (!display) throw apiError("ERR_NOT_FOUND", "请提供有效的 displayId");
    const scale = toDip ? 1 / display.scaleFactor : display.scaleFactor;
    // DIP values are local to the explicitly selected monitor, avoiding ambiguous mixed-DPI origins.
    return toDip ? { x: (value.x - display.bounds.x) * scale, y: (value.y - display.bounds.y) * scale }
      : { x: value.x * scale + display.bounds.x, y: value.y * scale + display.bounds.y };
  }
  async function convertScreenRect(value, displayId, toDip) {
    point(value);
    if (!Number.isFinite(value.width) || !Number.isFinite(value.height) || value.width < 0 || value.height < 0) throw apiError("ERR_INVALID_ARGUMENT", "矩形宽高须为非负有限数值");
    const displays = await screenRequest("displays");
    const display = displays.find((display) => display.id === displayId);
    if (!display) throw apiError("ERR_NOT_FOUND", "请提供有效的 displayId");
    const scale = toDip ? 1 / display.scaleFactor : display.scaleFactor;
    const position = toDip ? { x: (value.x - display.bounds.x) * scale, y: (value.y - display.bounds.y) * scale }
      : { x: value.x * scale + display.bounds.x, y: value.y * scale + display.bounds.y };
    return { ...position, width: value.width * scale, height: value.height * scale };
  }
  const filePaths = (paths) => typeof paths === "string" ? [paths] : paths;

  const api = Object.freeze({
    onPluginReady,
    onPluginError: (handler) => subscribe(errorHandlers, handler),
    onMainPush: (query, select) => {
      if (typeof query !== "function") return;
      pushQuery = query;
      pushSelect = typeof select === "function" ? select : null;
    },
    onPluginEnter,
    onPluginOut: (handler) => subscribe(outHandlers, handler),
    setSubInput,
    setSubInputValue,
    subInputFocus: focusSubInput,
    subInputBlur: () => {
      if (!subInput) return false;
      subInput.focusOnMount = false;
      subInput.input.blur();
      return true;
    },
    subInputSelect: () => {
      const control = subInput;
      if (!control) return false;
      focusSubInput();
      control.input.select();
      return true;
    },
    removeSubInput: async () => {
      if (!subInput) return false;
      subInput.container.remove();
      subInput = null;
      return true;
    },
    isWindows: () => true,
    isMacOS: () => false,
    isLinux: () => false,
    isDev: () => isDev,
    isDarkColors: () => matchMedia("(prefers-color-scheme: dark)").matches,
    getAppName: () => appName,
    getAppVersion: () => version,
    hasCapability: (name) => features.includes(name),
    getCapabilities: () => hostRequest("runtime", { op: "capabilities" }),
    getPermissions: async () => (await hostRequest("runtime", { op: "capabilities" })).permissions,
    showNotification,
    showSystemNotification: (body, options = {}) => hostRequest("notification", {body, featureCode:options.featureCode}),
    getFeatures: () => hostRequest("features", {op:"get"}),
    setFeature: (feature) => hostRequest("features", {op:"set",feature}),
    removeFeature: (code) => hostRequest("features", {op:"remove",code}),
    requestSchedule: (schedule) => hostRequest("plugin-schedules", {op:"request",schedule}),
    getSchedules: () => hostRequest("plugin-schedules", {op:"get"}),
    removeSchedule: (code) => hostRequest("plugin-schedules", {op:"remove",code}),
    onScheduleTrigger: (handler) => {
      if (typeof handler !== "function") throw apiError("ERR_INVALID_ARGUMENT", "handler 必须是函数");
      scheduleHandler = handler;
      return () => { if (scheduleHandler === handler) scheduleHandler = null; };
    },
    hideMainWindowPasteText: (text) => hostRequest("paste", {type:"text",data:text}),
    hideMainWindowPasteImage: pasteImage,
    hideMainWindowPasteFile: (paths) => hostRequest("paste", { type: "files", data: filePaths(paths) }),
    hideMainWindowTypeString: async (text) => {
      await pageRegistered;
      return hostRequest("paste", { type: "typeString", data: text, token: pageToken });
    },
    copyText: clipboard,
    copyImage,
    getClipboardImage: () => hostRequest("image-clipboard", { op: "read" }),
    copyFile: (paths) => hostRequest("file-clipboard", { op: "write", paths: filePaths(paths) }),
    getCopiedFiles: () => hostRequest("file-clipboard", { op: "read" }),
    getAllDisplays: () => screenRequest("displays"),
    getPrimaryDisplay: async () => (await screenRequest("displays")).find((display) => display.isPrimary) ?? null,
    getCursorScreenPoint: () => screenRequest("cursor"),
    getDisplayNearestPoint: async (value) => nearestDisplay(await screenRequest("displays"), value),
    getDisplayMatching: async (rect) => {
      point(rect);
      if (!Number.isFinite(rect.width) || !Number.isFinite(rect.height) || rect.width < 0 || rect.height < 0) throw apiError("ERR_INVALID_ARGUMENT", "矩形宽高无效");
      const displays = await screenRequest("displays");
      const area = ({ bounds }) => Math.max(0, Math.min(rect.x + rect.width, bounds.x + bounds.width) - Math.max(rect.x, bounds.x))
        * Math.max(0, Math.min(rect.y + rect.height, bounds.y + bounds.height) - Math.max(rect.y, bounds.y));
      return displays.reduce((best, display) => area(display) > area(best) ? display : best,
        nearestDisplay(displays, { x: rect.x + rect.width / 2, y: rect.y + rect.height / 2 }));
    },
    screenToDipPoint: (value, displayId) => convertScreenPoint(value, displayId, true),
    dipToScreenPoint: (value, displayId) => convertScreenPoint(value, displayId, false),
    screenToDipRect: (value, displayId) => convertScreenRect(value, displayId, true),
    dipToScreenRect: (value, displayId) => convertScreenRect(value, displayId, false),
    captureDisplay: (options) => screenRequest("capture", options),
    screenCapture: (options) => screenRequest("region", options),
    screenColorPick: () => screenRequest("color"),
    redirect: (plugin, code) => hostRequest("redirect", { plugin, code }),
    ai: aiService.ai,
    allAiModels: aiService.allAiModels,
    registerTool: aiService.registerTool,
    getPluginLocalDataPath: () => hostRequest("files", { op: "dataPath" }),
    getPluginTempPath: () => hostRequest("files", { op: "tempPath" }),
    showOpenDialog: (options = {}) => hostRequest("files", { op: "openDialog", options }),
    showSaveDialog: (options = {}) => hostRequest("files", { op: "saveDialog", options }),
    fs: fileSystem,
    getCurrentWindow: () => windowHandle(),
    getWindowType: () => windowType,
    createBrowserWindow: async (url, options = {}) => windowHandle((await hostRequest("window", { op: "create", url, options })).id),
    sendToParent: (data) => hostRequest("window", { op: "message", target: "parent", data }),
    requestParent: (data, options) => requestWindow("parent", data, options),
    onWindowMessage: (handler) => subscribe(messageHandlers, handler),
    onWindowRequest: (handler) => {
      if (typeof handler !== "function") throw apiError("ERR_INVALID_ARGUMENT", "handler 必须是函数");
      requestHandler = handler;
      return () => { if (requestHandler === handler) requestHandler = null; };
    },
    request: networkRequest,
    shellOpenExternal,
    getFileIcon,
    shellShowItemInFolder,
    dbStorage,
    db: Object.freeze(db),
  });
  Object.defineProperties(window, {
    wtools: { value: api },
    __wtoolsLifecycle: { value: lifecycle },
    __wtoolsHostEvent: { value: (token, event) => {
      if (token === pageToken && alive) receiveHostEvent(event);
    } },
    __wtoolsEnter: { value: (event) => { pending = event; flush(); } },
    __wtoolsMainPush: { value: async (id, selecting, payload) => {
      if (!ready || !pushQuery || seenPushRequests.has(id)) return;
      seenPushRequests.add(id);
      if (seenPushRequests.size > 32) seenPushRequests.delete(seenPushRequests.values().next().value);
      let body = "null";
      try {
        let reply = selecting ? (await pushSelect?.(payload)) === true : await pushQuery(payload);
        if (!selecting) {
          if (reply?.type === "list") reply = reply.data;
          reply = Array.isArray(reply) ? reply.slice(0, 12) : [];
        }
        const json = JSON.stringify(reply);
        if (new TextEncoder().encode(json).length <= 65_536) body = json;
      } catch (_) {}
      try {
        await fetch("/_wtools/main-push-reply/" + id, {
          method: "POST",
          headers: { "Content-Type": "application/json" },
          body,
        });
      } catch (_) {}
    } },
  });
})();
