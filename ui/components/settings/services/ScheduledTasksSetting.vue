<script setup>
import { computed, onBeforeUnmount, onMounted, ref } from "vue";
import { settingsHost } from "../../../host/settings";
import { useSettingsCollection } from "../../../settings/useSettingsCollection.js";

const props = defineProps({ query: { type: String, default: "" } });
const emit = defineEmits(["notice"]);
const draft = ref(null);
const { items: tasks, saving, load, mutate: persist } = useSettingsCollection({
  read: () => settingsHost.tasks(),
  write: (value) => settingsHost.tasks(value),
  report: (...args) => emit("notice", ...args),
});

const filtered = computed(() => {
  const q = props.query.trim().toLowerCase();
  return tasks.value.filter((item) =>
    !q || [item.name, item.cron, item.command].some((v) => v.toLowerCase().includes(q))
  );
});

function openEditor(item = null) {
  draft.value = item ? { ...item } : { id: "", name: "", cron: "0 * * * *", command: "", enabled: true };
}

async function saveDraft() {
  const editing = draft.value;
  if (!editing) return;
  if (!editing.id) editing.id = crypto.randomUUID();
  const entry = { ...editing };
  const saved = await persist((current) => {
    const exists = current.some((item) => item.id === entry.id);
    return exists ? current.map((item) => item.id === entry.id ? entry : item) : [...current, entry];
  }, "已保存定时任务");
  if (saved && draft.value === editing) draft.value = null;
}

let unlisten;
let disposed = false;
onMounted(async () => {
  try {
    const stop = await settingsHost.onTasksChanged(load);
    if (disposed) return stop();
    unlisten = stop;
  } catch (error) {
    if (!disposed) emit("notice", error, true);
  }
  if (!disposed) await load();
});
onBeforeUnmount(() => { disposed = true; unlisten?.(); });
</script>

<template>
  <section class="content-panel module-panel" aria-label="定时任务">
    <div class="module-topbar">
      <span class="setting-desc">WTools 运行期间，按本机时间匹配五字段 Cron 并执行唯一匹配的指令</span>
      <button type="button" class="control-btn primary" :disabled="saving" @click="openEditor()">新建任务</button>
    </div>

    <form v-if="draft" class="card editor-form" @submit.prevent="saveDraft">
      <label>任务名称 <input v-model="draft.name" required placeholder="例如：每日提醒" /></label>
      <label>Cron 表达式 <input v-model="draft.cron" required placeholder="0 9 * * *" /></label>
      <span class="setting-desc">分钟 小时 日期 月份 星期，支持数字、*、范围、逗号和步长，星期 0 或 7 为周日</span>
      <label>执行指令 <input v-model="draft.command" required placeholder="填写完整指令名、别名或指令 ID" /></label>
      <div class="setting-control">
        <button type="submit" class="control-btn primary" :disabled="saving">保存</button>
        <button type="button" class="control-btn" @click="draft = null">取消</button>
      </div>
    </form>

    <div v-if="!filtered.length && !draft" class="empty-state">
      <p class="empty-title">暂无定时任务</p>
      <p class="empty-hint">点击「新建任务」创建按 Cron 周期执行的任务</p>
    </div>

    <div v-else class="module-list">
      <div v-for="item in filtered" :key="item.id" class="card module-card">
        <div class="module-card-info">
          <span class="module-card-title">{{ item.name }}</span>
          <span class="setting-desc">{{ item.cron }} · {{ item.command }}</span>
          <span v-if="item.commandId && item.commandId !== item.command" class="setting-desc" style="overflow-wrap: anywhere">已绑定 {{ item.commandId }}</span>
          <span v-if="item.lastRunMinute != null" class="setting-desc">
            {{ new Date(item.lastRunMinute * 60000).toLocaleString() }} · {{ item.lastResult || '已触发' }}
          </span>
        </div>
        <div class="setting-control">
          <button type="button" class="control-btn" @click="persist((tasks) => tasks.map(t => t.id === item.id ? { ...t, enabled: !t.enabled } : t))">
            {{ item.enabled ? "已启用" : "已停用" }}
          </button>
          <button type="button" class="control-btn" @click="openEditor(item)">编辑</button>
          <button type="button" class="control-btn danger" @click="persist((tasks) => tasks.filter(t => t.id !== item.id), '已删除定时任务')">删除</button>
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
