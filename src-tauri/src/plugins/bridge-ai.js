(function createAI({ request, apiError, isAlive }) {
  const handlers = new Map();
  const namePattern = /^[A-Za-z0-9_-]{1,64}$/;
  function check(signal) {
    if (!isAlive()) throw apiError("ERR_PAGE_RELOADED", "插件页面已关闭或重新加载");
    if (signal?.aborted) throw signal.reason ?? apiError("ERR_ABORTED", "AI 请求已取消", "AbortError");
  }
  function connection(options, suffix) {
    if (!options || typeof options.baseUrl !== "string") throw apiError("ERR_INVALID_ARGUMENT", "请提供兼容 OpenAI 的 baseUrl，如 https://example.com/v1");
    let base;
    try { base = new URL(options.baseUrl); } catch { throw apiError("ERR_INVALID_ARGUMENT", "AI 服务地址无效"); }
    if (!/^https?:$/.test(base.protocol) || base.username || base.password || base.search || base.hash) {
      throw apiError("ERR_INVALID_ARGUMENT", "AI 服务地址须为不带账号密码、query 和 hash 的 HTTP(S) 地址");
    }
    base.pathname = base.pathname.replace(/\/+$/, "") + "/" + suffix;
    if (options.apiKey !== undefined && typeof options.apiKey !== "string") throw apiError("ERR_INVALID_ARGUMENT", "apiKey 须为字符串");
    const headers = { "Content-Type": "application/json" };
    if (options.apiKey) headers.Authorization = "Bearer " + options.apiKey;
    return { url: base.href, headers };
  }
  async function responseError(response) {
    // Keep credentials and provider response bodies out of error messages.
    await response.body?.cancel().catch(() => {});
    throw apiError("ERR_AI_RESPONSE", "AI 服务返回 HTTP " + response.status);
  }
  function registerTool(name, handler) {
    if (!namePattern.test(name) || typeof handler !== "function") throw apiError("ERR_INVALID_ARGUMENT", "工具须有有效名称和处理函数");
    if (!handlers.has(name) && handlers.size >= 64) throw apiError("ERR_LIMIT_EXCEEDED", "每个页面最多注册 64 个 AI 工具");
    handlers.set(name, handler);
    return () => { if (handlers.get(name) === handler) handlers.delete(name); };
  }
  async function invokeTool(name, args, context = {}) {
    check(context.signal);
    const handler = handlers.get(name);
    if (!handler) throw apiError("ERR_NOT_SUPPORTED", "插件没有注册此工具处理器");
    const result = await handler(args, context);
    check(context.signal);
    return result;
  }
  async function allAiModels(options) {
    check(options?.signal);
    const { url, headers } = connection(options, "models");
    const response = await request(url, { headers, signal: options.signal, timeout: options.timeout ?? 30_000 });
    if (!response.ok) return responseError(response);
    let result;
    try { result = await response.json(); } catch { throw apiError("ERR_AI_RESPONSE", "AI 模型列表不是有效 JSON"); }
    if (!Array.isArray(result?.data) || result.data.some((model) => typeof model?.id !== "string")) throw apiError("ERR_AI_RESPONSE", "AI 服务未返回有效的模型列表");
    check(options.signal);
    return result.data;
  }
  async function readStream(response, onChunk, signal) {
    if (!response.body) throw apiError("ERR_AI_RESPONSE", "AI 服务未返回流式正文");
    const reader = response.body.getReader();
    const decoder = new TextDecoder();
    const message = { role: "assistant", content: "" };
    const calls = new Map();
    let pending = "", lines = [], eventBytes = 0, received = 0, ended = false, finished = false, receivedChoice = false;
    let model, usage;
    async function dispatch() {
      if (!lines.length) return;
      const data = lines.join("\n"); lines = []; eventBytes = 0;
      if (data === "[DONE]") { ended = true; return; }
      let packet;
      try { packet = JSON.parse(data); } catch { throw apiError("ERR_AI_RESPONSE", "AI 服务返回了无效的 SSE 数据"); }
      if (!packet || typeof packet !== "object" || Array.isArray(packet)) throw apiError("ERR_AI_RESPONSE", "AI SSE 消息须为对象");
      if (packet.error) throw apiError("ERR_AI_RESPONSE", "AI 服务报告流式生成失败");
      model = packet.model ?? model; usage = packet.usage ?? usage;
      const choice = packet.choices?.find((choice) => choice.index === 0) ?? packet.choices?.[0];
      if (!choice) return;
      receivedChoice = true;
      if (choice.finish_reason) finished = true;
      const delta = choice.delta ?? {};
      for (const field of ["content", "reasoning_content"]) {
        if (delta[field] !== undefined && delta[field] !== null && typeof delta[field] !== "string") throw apiError("ERR_AI_RESPONSE", "AI 文本片段格式无效");
        if (delta[field]) message[field] = (message[field] ?? "") + delta[field];
      }
      if (delta.tool_calls !== undefined && !Array.isArray(delta.tool_calls)) throw apiError("ERR_AI_RESPONSE", "AI 工具片段格式无效");
      for (const item of delta.tool_calls ?? []) {
        if (!Number.isInteger(item.index) || item.index < 0 || item.index >= 64) throw apiError("ERR_AI_RESPONSE", "AI 工具索引无效");
        const call = calls.get(item.index) ?? { id: "", type: "function", function: { name: "", arguments: "" } };
        for (const part of [item.id, item.function?.name, item.function?.arguments]) {
          if (part !== undefined && typeof part !== "string") throw apiError("ERR_AI_RESPONSE", "AI 工具片段格式无效");
        }
        if (item.id) call.id += item.id;
        if (item.function?.name) call.function.name += item.function.name;
        if (item.function?.arguments) call.function.arguments += item.function.arguments;
        calls.set(item.index, call);
      }
      if (onChunk && (delta.content || delta.reasoning_content)) {
        check(signal);
        await onChunk({ content: delta.content ?? "", reasoningContent: delta.reasoning_content ?? "" });
      }
    }
    async function line(value) {
      value = value.replace(/\r$/, "");
      if (!value) await dispatch();
      else if (value.startsWith("data:")) {
        const data = value.slice(5).replace(/^ /, "");
        eventBytes += new TextEncoder().encode(data).length + 1;
        if (eventBytes > 1024 * 1024) throw apiError("ERR_LIMIT_EXCEEDED", "AI 单个 SSE 事件超过 1 MiB");
        lines.push(data);
      }
    }
    try {
      while (!ended) {
        check(signal);
        const { value, done } = await reader.read();
        if (value) {
          received += value.byteLength;
          if (received > 4 * 1024 * 1024) throw apiError("ERR_LIMIT_EXCEEDED", "AI 响应超过 4 MiB");
          pending += decoder.decode(value, { stream: true });
        }
        if (done) pending += decoder.decode();
        let newline;
        while (!ended && (newline = pending.search(/[\r\n]/)) >= 0) {
          if (!done && pending[newline] === "\r" && newline === pending.length - 1) break;
          const ending = pending[newline] === "\r" && pending[newline + 1] === "\n" ? 2 : 1;
          const value = pending.slice(0, newline); pending = pending.slice(newline + ending);
          await line(value);
        }
        if (pending.length > 1024 * 1024) throw apiError("ERR_LIMIT_EXCEEDED", "AI 单行 SSE 超过 1 MiB");
        if (done) {
          if (pending && !ended) await line(pending);
          if (!ended) await dispatch();
          break;
        }
      }
      if (!receivedChoice || (!ended && !finished)) throw apiError("ERR_AI_RESPONSE", "AI 流在生成完成前中断或未返回消息");
    } finally { await reader.cancel().catch(() => {}); reader.releaseLock(); }
    if (calls.size) message.tool_calls = [...calls.entries()].sort(([a], [b]) => a - b).map(([, call]) => call);
    return { message, model, usage };
  }
  async function ai(options, onChunk) {
    check(options?.signal);
    const { url, headers } = connection(options, "chat/completions");
    if (typeof options.model !== "string" || !options.model.trim() || !Array.isArray(options.messages) || !options.messages.length || options.messages.length > 256) {
      throw apiError("ERR_INVALID_ARGUMENT", "请提供 model 和 1–256 条 messages");
    }
    if (onChunk !== undefined && typeof onChunk !== "function") throw apiError("ERR_INVALID_ARGUMENT", "流式回调须为函数");
    if (options.stream !== undefined && typeof options.stream !== "boolean") throw apiError("ERR_INVALID_ARGUMENT", "stream 须为布尔值");
    const maxToolRounds = options.maxToolRounds ?? 4;
    if (!Number.isInteger(maxToolRounds) || maxToolRounds < 0 || maxToolRounds > 8) throw apiError("ERR_INVALID_ARGUMENT", "maxToolRounds 须为 0–8");
    const tools = options.tools ?? [];
    if (!Array.isArray(tools) || tools.length > 64 || tools.some((tool) => tool?.type !== "function" || !namePattern.test(tool.function?.name) || !handlers.has(tool.function.name))) {
      throw apiError("ERR_INVALID_ARGUMENT", "tools 须为已通过 registerTool 注册的 function 定义，最多 64 个");
    }
    const allowed = new Set(tools.map((tool) => tool.function.name));
    const messages = structuredClone(options.messages);
    const stream = !!onChunk || options.stream === true;
    for (let round = 0; round <= maxToolRounds; round++) {
      check(options.signal);
      const payload = { model: options.model, messages, stream };
      if (tools.length) payload.tools = tools;
      if (options.temperature !== undefined) {
        if (!Number.isFinite(options.temperature)) throw apiError("ERR_INVALID_ARGUMENT", "temperature 须为有限数值");
        payload.temperature = options.temperature;
      }
      if (options.maxTokens !== undefined) {
        if (!Number.isSafeInteger(options.maxTokens) || options.maxTokens < 1) throw apiError("ERR_INVALID_ARGUMENT", "maxTokens 须为正整数");
        payload.max_tokens = options.maxTokens;
      }
      const body = JSON.stringify(payload);
      if (new TextEncoder().encode(body).length > 2 * 1024 * 1024) throw apiError("ERR_LIMIT_EXCEEDED", "AI 请求超过 2 MiB");
      const response = await request(url, { method: "POST", headers, body, stream, signal: options.signal, timeout: options.timeout ?? 120_000 });
      if (!response.ok) return responseError(response);
      let result;
      if (stream) result = await readStream(response, onChunk, options.signal);
      else {
        let packet;
        try { packet = await response.json(); } catch { throw apiError("ERR_AI_RESPONSE", "AI 服务未返回有效 JSON"); }
        result = { message: packet?.choices?.[0]?.message, model: packet?.model, usage: packet?.usage };
      }
      check(options.signal);
      const message = result.message;
      if (!message || message.role !== "assistant" || (message.content !== null && message.content !== undefined && typeof message.content !== "string")) throw apiError("ERR_AI_RESPONSE", "AI 服务未返回有效消息");
      if (message.tool_calls !== undefined && message.tool_calls !== null && (!Array.isArray(message.tool_calls) || message.tool_calls.length > 64)) throw apiError("ERR_AI_RESPONSE", "AI 工具调用格式无效");
      if (!message.tool_calls?.length) return { content: message.content ?? "", reasoningContent: message.reasoning_content ?? "", model: result.model, usage: result.usage };
      if (round === maxToolRounds) throw apiError("ERR_LIMIT_EXCEEDED", "AI 工具调用达到轮数上限");
      messages.push(message);
      const seen = new Set();
      for (const call of message.tool_calls) {
        check(options.signal);
        const name = call.function?.name;
        if (call.type !== "function" || typeof call.id !== "string" || !call.id || seen.has(call.id) || !allowed.has(name) || !handlers.has(name)) {
          throw apiError("ERR_AI_RESPONSE", "AI 请求了未授权、重复或无效的工具");
        }
        seen.add(call.id);
        let args;
        try { args = JSON.parse(call.function.arguments || "{}"); } catch { throw apiError("ERR_AI_RESPONSE", "AI 工具参数不是有效 JSON"); }
        if (!args || typeof args !== "object" || Array.isArray(args)) throw apiError("ERR_AI_RESPONSE", "AI 工具参数须为对象");
        const value = await handlers.get(name)(args, { signal: options.signal });
        check(options.signal);
        let content;
        try { content = JSON.stringify(value ?? null); } catch { throw apiError("ERR_INVALID_ARGUMENT", "AI 工具返回值必须可 JSON 序列化"); }
        if (content.length > 1024 * 1024) throw apiError("ERR_LIMIT_EXCEEDED", "AI 工具返回内容超过 1 MiB");
        messages.push({ role: "tool", tool_call_id: call.id, content });
      }
    }
  }
  return Object.freeze({ ai, allAiModels, registerTool, invokeTool });
})
