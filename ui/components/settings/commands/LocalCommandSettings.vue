<script setup>
import { computed, nextTick, onBeforeUnmount, onMounted, ref } from "vue";
import { listen } from "../../../host/index.js";
import { commandsHost } from "../../../host/commands";

const props = defineProps({ query: { type: String, default: "" } });
const emit = defineEmits(["notice", "edit-tools"]);
const snapshot = ref(null);
const draft = ref(null);
const busy = ref(false);
const loadError = ref("");
const nameInput = ref(null);
const removeDialog = ref(null);
const removing = ref(null);
let alive = true;
let unlisten;

const rows = computed(() => {
  const query = props.query.trim().toLowerCase();
  return (snapshot.value?.tools ?? []).map((tool, index) => ({ tool, index }))
    .filter(({ tool }) => !query || [tool.name, tool.target, ...tool.keywords].some((value) =>
      value.toLowerCase().includes(query)));
});

async function load() {
  if (busy.value) return;
  busy.value = true;
  loadError.value = "";
  try {
    snapshot.value = await commandsHost.local();
    draft.value = null;
  } catch (error) {
    loadError.value = String(error);
  } finally {
    busy.value = false;
  }
}

function edit(index = null) {
  if (busy.value || !snapshot.value) return;
  const tool = index === null ? null : snapshot.value.tools[index];
  const keywords = tool?.keywords ?? [];
  draft.value = {
    index, revision: snapshot.value.revision,
    name: tool?.name ?? "", target: tool?.target ?? "",
    keywords: keywords.join("\n"), originalKeywords: keywords, enabled: tool?.enabled !== false,
  };
  nextTick(() => nameInput.value?.focus());
}

function setTarget(target) {
  draft.value.target = target;
  if (!draft.value.name.trim()) {
    draft.value.name = target.split(/[\\/]/).filter(Boolean).at(-1) ?? "";
  }
}

async function pick(directory) {
  const editing = draft.value;
  if (!editing || busy.value) return;
  busy.value = true;
  try {
    const path = await commandsHost.pickTarget(directory);
    if (path && draft.value === editing) setTarget(path);
  } catch (error) {
    emit("notice", error, true);
  } finally {
    busy.value = false;
  }
}

async function change(mutation, message) {
  if (busy.value) return;
  busy.value = true;
  try {
    snapshot.value = await commandsHost.local(mutation);
    draft.value = null;
    emit("notice", message);
  } catch (error) {
    emit("notice", error, true);
  } finally {
    busy.value = false;
  }
}

function save() {
  const { index, revision, name, target, keywords, originalKeywords, enabled } = draft.value;
  const list = keywords === originalKeywords.join("\n") ? originalKeywords : keywords.split(/\r?\n/);
  return change({ index, revision, input: { name, target, enabled, keywords: list } },
    "已保存本地命令");
}

function askRemove(row) {
  removing.value = { ...row, revision: snapshot.value.revision };
  removeDialog.value.showModal();
}

function remove() {
  const row = removing.value;
  if (removeDialog.value.returnValue === "remove" && row) {
    change({ index: row.index, revision: row.revision, input: null }, "已移除本地命令");
  }
  removeDialog.value.returnValue = "";
  removing.value = null;
}

onMounted(async () => {
  load();
  try {
    const dispose = await listen("tauri://drag-drop", ({ payload }) => {
      if (busy.value || removeDialog.value?.open || !snapshot.value || payload?.paths?.length !== 1) return;
      if (!draft.value) edit();
      setTarget(payload.paths[0]);
    });
    if (alive) unlisten = dispose;
    else dispose();
  } catch (error) {
    emit("notice", error, true);
  }
});
onBeforeUnmount(() => { alive = false; unlisten?.(); });
defineExpose({ isModalOpen: () => Boolean(removeDialog.value?.open) });
</script>

<template>
  <section class="content-panel local-commands" aria-label="本地启动">
    <div class="panel-header">
      <div class="button-group">
        <button type="button" class="control-btn primary" :disabled="busy || !snapshot" @click="edit()">新增命令</button>
        <button type="button" class="control-btn" :disabled="busy" @click="load">重新加载</button>
        <button type="button" class="control-btn" @click="$emit('edit-tools')">编辑 tools.json</button>
      </div>
    </div>
    <p v-if="loadError" role="alert" class="load-error">{{ loadError }}</p>
    <form v-if="draft" class="card editor" @submit.prevent="save">
      <label>名称 <input ref="nameInput" v-model="draft.name" required :disabled="busy" /></label>
      <label>目标 <input v-model="draft.target" placeholder="本地绝对路径或 HTTP(S) 网址" required :disabled="busy" /></label>
      <div class="setting-control">
        <button type="button" class="control-btn" :disabled="busy" @click="pick(false)">选择文件</button>
        <button type="button" class="control-btn" :disabled="busy" @click="pick(true)">选择文件夹</button>
      </div>
      <label>关键词 <textarea v-model="draft.keywords" rows="2" placeholder="每行一个关键词" :disabled="busy"></textarea></label>
      <label class="enabled"><input v-model="draft.enabled" type="checkbox" :disabled="busy" /> 在启动器中启用</label>
      <div class="setting-control">
        <button type="submit" class="control-btn primary" :disabled="busy">保存</button>
        <button type="button" class="control-btn" :disabled="busy" @click="draft = null">取消</button>
      </div>
    </form>
    <div v-if="snapshot && !rows.length" class="empty-state local-empty">
      <svg class="empty-icon" width="44" height="44" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.5" aria-hidden="true">
        <path d="M3 7a2 2 0 0 1 2-2h4l2 2h8a2 2 0 0 1 2 2v8a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2V7z" />
      </svg>
      <p class="empty-title">{{ query ? "没有匹配的本地命令" : "暂无本地启动项" }}</p>
      <p class="empty-hint">{{ query ? "换个关键词试试" : "点击「新增命令」或直接拖拽文件 / 文件夹到窗口中添加" }}</p>
    </div>
    <div v-else class="local-list">
      <div v-for="row in rows" :key="row.index" class="card local-card">
        <div class="local-info">
          <div class="local-title-row">
            <span class="local-name">{{ row.tool.name }}</span>
            <span v-if="row.tool.enabled === false" class="status-tag">已停用</span>
          </div>
          <span class="setting-desc target" :title="row.tool.target">{{ row.tool.target }}</span>
          <span v-if="row.tool.keywords.length" class="setting-desc">{{ row.tool.keywords.join(" · ") }}</span>
        </div>
        <div class="setting-control">
          <button type="button" class="control-btn" :disabled="busy" @click="edit(row.index)">编辑</button>
          <button type="button" class="control-btn danger" :disabled="busy" @click="askRemove(row)">移除</button>
        </div>
      </div>
    </div>
    <dialog ref="removeDialog" aria-label="移除本地命令" @close="remove">
      <p>从启动器移除「{{ removing?.tool.name }}」？</p>
      <form method="dialog" class="dialog-actions">
        <button class="control-btn" value="cancel" autofocus>取消</button>
        <button class="control-btn danger" value="remove">移除</button>
      </form>
    </dialog>
  </section>
</template>

<style scoped>
.local-commands {
  background: var(--bg-color);
  padding: 20px;
}
.panel-header {
  display: flex;
  justify-content: flex-end;
  align-items: center;
  margin-bottom: 16px;
}
.button-group {
  display: flex;
  gap: 10px;
  flex-wrap: wrap;
}
.load-error {
  color: var(--danger-color);
  font-size: 13px;
  margin-bottom: 12px;
}
.editor {
  display: grid;
  gap: 10px;
  margin-bottom: 16px;
}
.editor label:not(.enabled) {
  display: grid;
  gap: 5px;
  font-size: 13px;
  font-weight: 500;
}
.editor input:not([type="checkbox"]), .editor textarea {
  padding: 7px 10px;
  color: var(--text-color);
  background: var(--control-bg);
  border: 1.5px solid var(--control-border);
  border-radius: 6px;
  font-size: 13px;
  transition: all 0.2s ease;
}
.editor input:not([type="checkbox"]):focus, .editor textarea:focus {
  outline: none;
  border-color: color-mix(in srgb, var(--primary-color), black 15%);
  background: var(--active-bg);
}
.enabled {
  display: flex;
  align-items: center;
  gap: 8px;
  font-size: 13px;
}
.local-empty {
  border: 2px dashed var(--control-border);
  border-radius: 12px;
  background: var(--card-bg);
  min-height: 260px;
}
.local-list {
  display: flex;
  flex-direction: column;
  gap: 8px;
}
.local-card {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 14px;
}
.local-info {
  flex: 1;
  min-width: 0;
  display: flex;
  flex-direction: column;
  gap: 4px;
}
.local-title-row {
  display: flex;
  align-items: center;
  gap: 8px;
}
.local-name {
  font-size: 14px;
  font-weight: 500;
}
.status-tag {
  font-size: 11px;
  padding: 1px 7px;
  border-radius: 10px;
  background: var(--control-bg);
  color: var(--danger-color);
}
.target { overflow-wrap: anywhere; }
</style>
