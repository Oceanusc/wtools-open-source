<script setup>
import { computed, onMounted, ref } from "vue";
import { settingsHost } from "../../../host/settings";

const emit = defineEmits(["notice"]);
const config = ref({ enabled: false, mcpEnabled: false, port: 31200, token: "", running: false });
const saving = ref(false);
const endpoint = computed(() => `http://127.0.0.1:${config.value.port}`);

async function load() {
  try {
    config.value = await settingsHost.http();
  } catch (error) {
    emit("notice", error, true);
  }
}

async function save() {
  if (saving.value) return;
  saving.value = true;
  try {
    config.value = await settingsHost.http({ enabled: config.value.enabled, mcpEnabled: config.value.mcpEnabled, port: Number(config.value.port) || 31200, token: config.value.token });
    emit("notice", config.value.enabled ? "HTTP 服务配置已更新" : "已停止 HTTP 服务");
  } catch (error) {
    emit("notice", error, true);
    await load();
  } finally {
    saving.value = false;
  }
}

onMounted(load);
</script>

<template>
  <section class="content-panel http-panel" aria-label="HTTP 服务">
    <div class="setting-group">
      <h3 class="setting-group-title">本地 HTTP 服务</h3>
      <div class="setting-item">
        <div class="setting-label">
          <span>启用 HTTP 服务</span>
          <span class="setting-desc">开启后在本地回环地址监听状态接口，供外部工具集成</span>
        </div>
        <div class="setting-control">
          <span class="status-badge" :class="{ running: config.running }">
            {{ config.running ? "运行中" : "未运行" }}
          </span>
          <input v-model="config.enabled" type="checkbox" aria-label="启用 HTTP 服务" :disabled="saving" @change="save" />
        </div>
      </div>
      <div class="setting-item">
        <div class="setting-label">
          <span>监听端口</span>
          <span class="setting-desc">仅监听 127.0.0.1 本地回环地址（1024–65535）</span>
        </div>
        <div class="setting-control">
          <input v-model.number="config.port" class="history-retention" type="number" min="1024" max="65535" :disabled="saving" />
          <button type="button" class="control-btn" :disabled="saving" @click="save">应用</button>
        </div>
      </div>
      <div class="setting-item">
        <div class="setting-label">
          <span>Bearer Token（可选）</span>
          <span class="setting-desc">留空则允许本机免鉴权访问</span>
        </div>
        <div class="setting-control">
          <input v-model="config.token" class="token-input" type="text" placeholder="可选鉴权令牌" :disabled="saving" />
          <button type="button" class="control-btn" :disabled="saving" @click="save">保存</button>
        </div>
      </div>
      <div v-if="config.running" class="setting-item">
        <div class="setting-label">
          <span>服务地址</span>
          <span class="setting-desc">{{ endpoint }}</span>
        </div>
      </div>
      <div class="setting-item">
        <div class="setting-label">
          <span>提供插件 MCP 工具</span>
          <span class="setting-desc">允许持有 Token 的本机 AI 客户端调用插件声明的工具。需先启用 HTTP 服务并设置 Token。</span>
        </div>
        <div class="setting-control">
          <input v-model="config.mcpEnabled" type="checkbox" aria-label="提供插件 MCP 工具"
            :disabled="saving || !config.enabled || !config.token.trim()" @change="save" />
        </div>
      </div>
      <div v-if="config.running && config.mcpEnabled" class="setting-item">
        <div class="setting-label">
          <span>MCP 地址</span>
          <span class="setting-desc">{{ endpoint }}/mcp · Streamable HTTP，使用 Authorization: Bearer Token</span>
        </div>
      </div>
    </div>
  </section>
</template>

<style scoped>
.http-panel { background: var(--bg-color); padding: 20px; }
.status-badge {
  padding: 3px 8px; border-radius: 10px; font-size: 12px;
  background: var(--control-bg); border: 1px solid var(--control-border); color: var(--text-secondary);
}
.status-badge.running { background: var(--active-bg); color: var(--primary-color); border-color: var(--primary-color); }
.token-input {
  width: 180px; min-height: 32px; padding: 5px 10px; border: 1.5px solid var(--control-border);
  border-radius: 6px; background: var(--control-bg); color: var(--text-color); font-size: 13px;
}
.http-panel input[type="checkbox"] {
  appearance: none; position: relative; display: inline-block; width: 44px; height: 24px; margin: 0;
  border: 2px solid var(--control-border); border-radius: 24px; background: var(--control-bg); cursor: pointer; transition: all 0.25s ease;
}
.http-panel input[type="checkbox"]::before {
  content: ""; position: absolute; left: 2px; top: 2px; width: 16px; height: 16px; border-radius: 50%;
  background: var(--text-color); transition: all 0.25s ease;
}
.http-panel input[type="checkbox"]:checked {
  border-color: color-mix(in srgb, var(--primary-color), black 15%);
  background: color-mix(in srgb, var(--primary-color), black 15%);
}
.http-panel input[type="checkbox"]:checked::before { transform: translateX(20px); background: #ffffff; }
</style>
