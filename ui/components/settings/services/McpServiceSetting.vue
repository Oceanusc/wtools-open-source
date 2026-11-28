<script setup>
import { computed, onMounted, ref } from "vue";
import { settingsHost } from "../../../host/settings";
import { useSettingsCollection } from "../../../settings/useSettingsCollection.js";

const props = defineProps({ query: { type: String, default: "" } });
const emit = defineEmits(["notice"]);
const draft = ref(null);
const { items: services, saving, load, mutate: persist } = useSettingsCollection({
  read: () => settingsHost.mcp(),
  write: (value) => settingsHost.mcp(value),
  report: (...args) => emit("notice", ...args),
});

const filtered = computed(() => {
  const q = props.query.trim().toLowerCase();
  return services.value.filter((item) =>
    !q || [item.name, item.commandOrUrl, item.args].some((v) => v.toLowerCase().includes(q))
  );
});

function openEditor(item = null) {
  draft.value = item ? { ...item } : { id: "", name: "", transport: "stdio", commandOrUrl: "", args: "", enabled: true };
}

async function saveDraft() {
  const editing = draft.value;
  if (!editing) return;
  if (!editing.id) editing.id = crypto.randomUUID();
  const entry = { ...editing };
  const saved = await persist((current) => {
    const exists = current.some((item) => item.id === entry.id);
    return exists ? current.map((item) => item.id === entry.id ? entry : item) : [...current, entry];
  }, "已保存 MCP 服务配置");
  if (saved && draft.value === editing) draft.value = null;
}

onMounted(load);
</script>

<template>
  <section class="content-panel module-panel" aria-label="MCP 服务">
    <div class="module-topbar">
      <span class="setting-desc">管理本地或远程 MCP（Model Context Protocol）服务配置</span>
      <button type="button" class="control-btn primary" :disabled="saving" @click="openEditor()">添加 MCP 服务</button>
    </div>

    <form v-if="draft" class="card editor-form" @submit.prevent="saveDraft">
      <label>服务名称 <input v-model="draft.name" required placeholder="例如：filesystem / github" /></label>
      <label>传输类型
        <select v-model="draft.transport">
          <option value="stdio">stdio（本地命令）</option>
          <option value="sse">SSE / HTTP</option>
        </select>
      </label>
      <label>{{ draft.transport === 'stdio' ? '启动命令' : '服务 URL' }}
        <input v-model="draft.commandOrUrl" required :placeholder="draft.transport === 'stdio' ? 'npx' : 'http://127.0.0.1:8000/sse'" />
      </label>
      <label>参数 <input v-model="draft.args" placeholder="-y @modelcontextprotocol/server-filesystem ." /></label>
      <div class="setting-control">
        <button type="submit" class="control-btn primary" :disabled="saving">保存</button>
        <button type="button" class="control-btn" @click="draft = null">取消</button>
      </div>
    </form>

    <div v-if="!filtered.length && !draft" class="empty-state">
      <p class="empty-title">暂无 MCP 服务</p>
      <p class="empty-hint">点击「添加 MCP 服务」配置标准 MCP 工具服务</p>
    </div>

    <div v-else class="module-list">
      <div v-for="item in filtered" :key="item.id" class="card module-card">
        <div class="module-card-info">
          <span class="module-card-title">{{ item.name }}</span>
          <span class="setting-desc">{{ item.transport.toUpperCase() }} · {{ item.commandOrUrl }} {{ item.args }}</span>
        </div>
        <div class="setting-control">
          <button type="button" class="control-btn" @click="persist((services) => services.map(s => s.id === item.id ? { ...s, enabled: !s.enabled } : s))">
            {{ item.enabled ? "已启用" : "已停用" }}
          </button>
          <button type="button" class="control-btn" @click="openEditor(item)">编辑</button>
          <button type="button" class="control-btn danger" @click="persist((services) => services.filter(s => s.id !== item.id), '已删除 MCP 服务')">删除</button>
        </div>
      </div>
    </div>
  </section>
</template>

<style scoped>
.module-panel { background: var(--bg-color); padding: 20px; display: flex; flex-direction: column; gap: 16px; }
.module-topbar { display: flex; align-items: center; justify-content: space-between; gap: 12px; }
.module-list { display: flex; flex-direction: column; gap: 8px; }
.module-card { display: flex; align-items: center; justify-content: space-between; gap: 12px; }
.module-card-info { display: flex; flex-direction: column; gap: 4px; min-width: 0; }
.module-card-title { font-size: 14px; font-weight: 500; }
.editor-form { display: grid; gap: 10px; }
.editor-form label { display: grid; gap: 4px; font-size: 13px; font-weight: 500; }
.editor-form input, .editor-form select {
  padding: 7px 10px; border: 1.5px solid var(--control-border); border-radius: 6px;
  background: var(--control-bg); color: var(--text-color); font-size: 13px;
}
</style>
