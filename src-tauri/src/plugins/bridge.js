(() => {
  "use strict";
  const { appName, version, isDev, firstEnter } = __WTOOLS_BOOTSTRAP_JSON__;
  let pending = firstEnter;
  let active = null;
  let ready = document.readyState !== "loading";
  let enterHandler = null;
  let subInput = null;
  let notification = null;
  let notificationTimer;
  let pushQuery = null;
  let pushSelect = null;
  const seenPushRequests = new Set();
  const storage = "wtools:kv:";
  const docs = "wtools:doc:";
  const keys = (prefix) => Object.keys(localStorage).filter((key) => key.startsWith(prefix));
  const read = (key) => {
    const raw = localStorage.getItem(key);
    return raw === null ? null : JSON.parse(raw);
  };
  const write = (key, value) => {
    if (value === undefined) localStorage.removeItem(key);
    else localStorage.setItem(key, JSON.stringify(value));
  };
  const flush = () => {
    if (!ready || !enterHandler || pending === null) return;
    const event = pending;
    pending = null;
    active = event;
    enterHandler(event);
  };
  function onPluginEnter(handler) {
    if (typeof handler !== "function") return;
    enterHandler = handler;
    if (pending === null && active !== null) pending = active;
    queueMicrotask(flush);
  }
  document.addEventListener("DOMContentLoaded", () => {
    ready = true;
    mountSubInput();
    mountNotification();
    flush();
  }, { once: true });

  const db = {
    get: (id) => read(docs + id),
    put: (doc) => {
      const id = String(doc._id || crypto.randomUUID());
      const previous = read(docs + id);
      const next = (Number.parseInt(previous?._rev, 10) || 0) + 1;
      const rev = next + "-" + crypto.randomUUID();
      write(docs + id, { ...doc, _id: id, _rev: rev });
      return { ok: true, id, rev };
    },
    remove: (doc) => {
      const id = typeof doc === "string" ? doc : doc._id;
      localStorage.removeItem(docs + id);
      return { ok: true, id };
    },
    allDocs: (prefix) => keys(docs)
      .filter((key) => !prefix || (typeof prefix === "string" && key.slice(docs.length).startsWith(prefix)))
      .map(read),
  };
  const attachment = async (operation, id, fields = {}) => {
    const response = await fetch("/_wtools/attachments", {
      method: "POST",
      headers: { "Content-Type": "application/json" },
      body: JSON.stringify({ operation, id: String(id), ...fields }),
    });
    const result = await response.json().catch(() => null);
    if (!response.ok) throw new Error(result?.error || "无法处理插件附件");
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
    ...Object.fromEntries(Object.entries(db).map(([name, handler]) => [name, async (...args) => handler(...args)])),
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
  const clipboard = async (value) => {
    const response = await fetch("/_wtools/clipboard", {
      method: "POST",
      headers: { "Content-Type": "application/json" },
      body: JSON.stringify(String(value)),
    });
    const result = await response.json();
    if (response.status === 403) {
      const error = new Error(result.error || "插件未获剪贴板权限");
      error.name = "NotAllowedError";
      throw error;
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
    if (!response.ok || !result?.opened) throw new Error(result?.error || "无法打开外链。");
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
    if (!response.ok || !result) throw new Error(result?.error || "文件操作失败。");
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

  async function networkRequest(url, options = {}) {
    if (!options || typeof options !== "object" || Array.isArray(options)) {
      throw new TypeError("网络请求选项必须是对象。");
    }
    const supported = new Set(["method", "headers", "body", "signal", "timeout"]);
    if (Object.keys(options).some((key) => !supported.has(key))) {
      throw new TypeError("网络请求仅支持 method、headers、body、signal 和 timeout 选项。");
    }
    const { timeout = 30_000, ...init } = options;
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
    const cancel = () => {
      fetch("/_wtools/network-cancel", {
        method: "POST", headers: { "Content-Type": "application/json" },
        body: JSON.stringify({ id }), keepalive: true,
      }).catch(() => {});
    };
    signal.addEventListener("abort", cancel, { once: true });
    try {
      checkAbort();
      const response = await fetch("/_wtools/network-request", {
        method: "POST", headers: { "X-WTools-Request": btoa(encoded) }, body, signal,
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

  const api = Object.freeze({
    onMainPush: (query, select) => {
      if (typeof query !== "function") return;
      pushQuery = query;
      pushSelect = typeof select === "function" ? select : null;
    },
    onPluginEnter,
    onPluginOut: (handler) => {
      if (typeof handler === "function") window.addEventListener("pagehide", () => handler(false));
    },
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
    showNotification,
    copyText: clipboard,
    request: networkRequest,
    shellOpenExternal,
    getFileIcon,
    shellShowItemInFolder,
    dbStorage: Object.freeze({
      getItem: (key) => read(storage + key),
      setItem: (key, value) => write(storage + key, value),
      removeItem: (key) => localStorage.removeItem(storage + key),
    }),
    db: Object.freeze(db),
  });
  Object.defineProperties(window, {
    wtools: { value: api },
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
