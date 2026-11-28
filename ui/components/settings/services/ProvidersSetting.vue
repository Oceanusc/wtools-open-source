<script setup>
import { computed, onMounted, ref } from "vue";
import { settingsHost } from "../../../host/settings";
import { useSettingsCollection } from "../../../settings/useSettingsCollection.js";

const props = defineProps({ query: { type: String, default: "" } });
const emit = defineEmits(["notice"]);
const activeTab = ref("ai");
const draft = ref(null);
const { items: providers, saving, load, mutate: persist } = useSettingsCollection({
  read: () => settingsHost.providers(),
  write: (value) => settingsHost.providers(value),
  report: (...args) => emit("notice", ...args),
});

const filtered = computed(() => {
  const q = props.query.trim().toLowerCase();
  return providers.value.filter((item) =>
    item.category === activeTab.value &&
    (!q || [item.name, item.model, item.baseUrl].some((v) => v.toLowerCase().includes(q)))
  );
});

function openEditor(item = null) {
  draft.value = item
    ? { ...item }
    : { id: "", category: activeTab.value, name: "", baseUrl: "", apiKey: "", model: "", enabled: true };
}

async function saveDraft() {
  const editing = draft.value;
  if (!editing) return;
  if (!editing.id) editing.id = crypto.randomUUID();
  const entry = { ...editing };
  const saved = await persist((current) => {
    const exists = current.some((item) => item.id === entry.id);
    return exists ? current.map((item) => item.id === entry.id ? entry : item) : [...current, entry];
  }, "已保存供应商配置");
  if (saved && draft.value === editing) draft.value = null;
}

function toggleProvider(item) {
  return persist((current) => current.map((provider) => provider.id === item.id ? { ...provider, enabled: !provider.enabled } : provider));
}

function removeProvider(id) {
  return persist((current) => current.filter((provider) => provider.id !== id), "已删除供应商");
}

onMounted(load);
</script>

<template>
  <section class="content-panel module-panel" aria-label="提供商">
    <div class="module-topbar">
      <div class="tab-group" role="tablist">
        <button type="button" class="tab-btn" :class="{ active: activeTab === 'ai' }" @click="activeTab = 'ai'">AI</button>
        <button type="button" class="tab-btn" :class="{ active: activeTab === 'translate' }" @click="activeTab = 'translate'">翻译</button>
        <button type="button" class="tab-btn" :class="{ active: activeTab === 'ocr' }" @click="activeTab = 'ocr'">OCR</button>
      </div>
      <button type="button" class="control-btn primary" :disabled="saving" @click="openEditor()">添加供应商</button>
    </div>

    <form v-if="draft" class="card editor-form" @submit.prevent="saveDraft">
      <label>名称 <input v-model="draft.name" required placeholder="例如：OpenAI / DeepSeek" /></label>
      <label>接口地址 <input v-model="draft.baseUrl" placeholder="https://api.openai.com/v1" /></label>
      <label>API Key <input v-model="draft.apiKey" type="password" placeholder="sk-..." /></label>
      <label>默认模型 <input v-model="draft.model" placeholder="例如：gpt-4o-mini" /></label>
      <div class="setting-control">
        <button type="submit" class="control-btn primary" :disabled="saving">保存</button>
        <button type="button" class="control-btn" @click="draft = null">取消</button>
      </div>
    </form>

    <div v-if="!filtered.length && !draft" class="empty-state">
      <p class="empty-title">暂无供应商</p>
      <p class="empty-hint">点击右上角「添加供应商」配置自定义接口与模型</p>
    </div>

    <div v-else class="module-list">
      <div v-for="item in filtered" :key="item.id" class="card module-card">
        <div class="module-card-info">
          <span class="module-card-title">{{ item.name }}</span>
          <span class="setting-desc">{{ item.model || "未指定模型" }} · {{ item.baseUrl || "默认地址" }}</span>
        </div>
        <div class="setting-control">
          <button type="button" class="control-btn" @click="toggleProvider(item)">{{ item.enabled ? "已启用" : "已停用" }}</button>
          <button type="button" class="control-btn" @click="openEditor(item)">编辑</button>
          <button type="button" class="control-btn danger" @click="removeProvider(item.id)">删除</button>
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
.editor-form input {
  padding: 7px 10px; border: 1.5px solid var(--control-border); border-radius: 6px;
  background: var(--control-bg); color: var(--text-color); font-size: 13px;
}
</style>
