<script setup>
import { nextTick, onBeforeUnmount, onMounted, ref, watch } from "vue";
import { listen } from "../../../host/index.js";
import { commandsHost } from "../../../host/commands";
import { useIconSource } from "../../../shared/useIconSource";
import AdaptiveIcon from "../../AdaptiveIcon.vue";

const iconSource = useIconSource();
const props = defineProps({ query: { type: String, default: "" } });
const emit = defineEmits(["notice", "shortcut"]);
const categories = {
  all: "全部来源", app: "应用", system: "系统", tool: "本地启动", plugin: "插件",
};
const kinds = { entry: "插件入口", text: "关键词", regex: "正则文本", over: "任意文本", img: "图片", files: "文件", window: "窗口" };
const category = ref("all");
const catalog = ref(null);
const loading = ref(false);
const saving = ref(false);
const edit = ref(null);
const aliasesInput = ref(null);
const editor = ref(null);
const dispose = [];
let timer;
let sequence = 0;
let active = true;

async function load(page = catalog.value?.page ?? 1) {
  const request = ++sequence;
  loading.value = true;
  try {
    const next = await commandsHost.catalog({ query: props.query, category: category.value, page });
    if (active && request === sequence) catalog.value = next;
  } catch (error) {
    if (active && request === sequence) emit("notice", error, true);
  } finally {
    if (active && request === sequence) loading.value = false;
  }
}

function reloadFirstPage() {
  clearTimeout(timer);
  sequence++;
  loading.value = true;
  timer = setTimeout(() => load(1), 120);
}

function editAliases(row) {
  edit.value = { row, text: row.aliases.join("\n") };
  nextTick(() => {
    editor.value?.scrollIntoView({ block: "nearest" });
    aliasesInput.value?.focus();
  });
}

async function save(row, options, message) {
  if (saving.value) return;
  saving.value = true;
  try {
    await commandsHost.setOptions(row.id, options);
    if (edit.value?.row.id === row.id) edit.value = null;
    if (active) {
      await load();
      if (active) emit("notice", message);
    }
  } catch (error) {
    if (active) emit("notice", error, true);
  } finally {
    saving.value = false;
  }
}

function saveAliases() {
  const { row, text } = edit.value;
  return save(row, { enabled: row.enabled, aliases: text.split(/\r?\n/) }, "已保存指令别名");
}

function toggle(row) {
  return save(row, { enabled: !row.enabled, aliases: row.aliases }, row.enabled ? "已停用指令" : "已启用指令");
}

watch([() => props.query, category], reloadFirstPage);
onMounted(() => {
  load(1);
  for (const event of ["catalog-loaded", "plugins-changed"]) {
    listen(event, () => { if (active) load(); }).then((unlisten) => {
      if (active) dispose.push(unlisten);
      else unlisten();
    }).catch((error) => { if (active) emit("notice", error, true); });
  }
});
onBeforeUnmount(() => {
  active = false;
  clearTimeout(timer);
  dispose.forEach((unlisten) => unlisten());
});
defineExpose({ load });
</script>

<template>
  <section class="all-commands-container" aria-label="所有指令">
    <aside class="sources-panel" aria-label="指令来源">
      <div class="panel-header">
        <h3>指令来源</h3>
      </div>
      <div class="sources-list">
        <div class="section-divider"><span>分类</span></div>
        <button
          v-for="(label, value) in categories"
          :key="value"
          type="button"
          class="source-item"
          :class="{ active: category === value }"
          @click="category = value"
        >
          <span class="source-icon" aria-hidden="true">
            <svg v-if="value === 'all'" width="15" height="15" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round">
              <rect x="3" y="3" width="7" height="7" rx="1.5" /><rect x="14" y="3" width="7" height="7" rx="1.5" />
              <rect x="3" y="14" width="7" height="7" rx="1.5" /><rect x="14" y="14" width="7" height="7" rx="1.5" />
            </svg>
            <svg v-else-if="value === 'app'" width="15" height="15" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round">
              <rect x="2" y="3" width="20" height="14" rx="2" /><path d="M8 21h8M12 17v4" />
            </svg>
            <svg v-else-if="value === 'system'" width="15" height="15" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round">
              <circle cx="12" cy="12" r="3" />
              <path d="M19.4 15a1.65 1.65 0 0 0 .33 1.82l.06.06a2 2 0 1 1-2.83 2.83l-.06-.06a1.65 1.65 0 0 0-1.82-.33 1.65 1.65 0 0 0-1 1.51V21a2 2 0 1 1-4 0v-.09A1.65 1.65 0 0 0 9 19.4a1.65 1.65 0 0 0-1.82.33l-.06.06a2 2 0 1 1-2.83-2.83l.06-.06a1.65 1.65 0 0 0 .33-1.82 1.65 1.65 0 0 0-1.51-1H3a2 2 0 1 1 0-4h.09A1.65 1.65 0 0 0 4.6 9a1.65 1.65 0 0 0-.33-1.82l-.06-.06a2 2 0 1 1 2.83-2.83l.06.06a1.65 1.65 0 0 0 1.82.33H9a1.65 1.65 0 0 0 1-1.51V3a2 2 0 1 1 4 0v.09a1.65 1.65 0 0 0 1 1.51 1.65 1.65 0 0 0 1.82-.33l.06-.06a2 2 0 1 1 2.83 2.83l-.06.06a1.65 1.65 0 0 0-.33 1.82V9c.26.6.77 1 1.51 1H21a2 2 0 1 1 0 4h-.09a1.65 1.65 0 0 0-1.51 1z" />
            </svg>
            <svg v-else-if="value === 'tool'" width="15" height="15" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round">
              <path d="M3 7a2 2 0 0 1 2-2h4l2 2h8a2 2 0 0 1 2 2v8a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2V7z" />
            </svg>
            <svg v-else width="15" height="15" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round">
              <path d="M12 2v6m0 0a2 2 0 1 0 0 4m0-4a2 2 0 1 1 0 4m6 2v6m-12-6v6m-2-6h16" />
            </svg>
          </span>
          <span class="source-name">{{ label }}</span>
          <span v-if="catalog?.counts" class="source-badge">{{ catalog.counts[value] ?? 0 }}</span>
        </button>
      </div>
    </aside>

    <div class="commands-panel">
      <div class="panel-header">
        <div class="tab-group" role="tablist" aria-label="指令统计">
          <span class="tab-btn active">
            <span>{{ categories[category] }}</span>
            <span class="tab-count" aria-live="polite">
              {{ loading || catalog?.loading ? "…" : (catalog?.total ?? 0) }}
            </span>
          </span>
        </div>
      </div>

      <div class="commands-content">
        <form v-if="edit" ref="editor" class="card alias-editor" @submit.prevent="saveAliases">
          <label for="command-aliases">{{ edit.row.title }} 的别名</label>
          <textarea id="command-aliases" ref="aliasesInput" v-model="edit.text" rows="3"
            :disabled="saving" placeholder="每行一个别名"></textarea>
          <div class="setting-control">
            <button type="submit" class="control-btn primary" :disabled="saving">保存</button>
            <button type="button" class="control-btn" :disabled="saving" @click="edit = null">取消</button>
          </div>
        </form>

        <div v-if="!loading && !catalog?.loading && !catalog?.rows.length" class="empty-state">
          <svg class="empty-icon" width="44" height="44" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.5" aria-hidden="true">
            <circle cx="11" cy="11" r="7" />
            <path d="M20 20l-3.5-3.5" stroke-linecap="round" />
          </svg>
          <p class="empty-title">暂无匹配指令</p>
          <p class="empty-hint">尝试调整搜索关键词或切换左侧指令来源</p>
        </div>

        <div v-else class="command-list">
          <div v-for="row in catalog?.rows" :key="row.id" class="card command-card" :class="{ disabled: !row.enabled || !row.available }">
            <div class="command-icon-wrap">
              <AdaptiveIcon
                v-if="row.iconSources || row.icon"
                :src="iconSource(row, 32)"
                class="command-icon"
                alt=""
                draggable="false"
              />
              <div v-else class="command-icon-placeholder">
                {{ row.title.charAt(0).toUpperCase() }}
              </div>
            </div>
            <div class="command-info">
              <div class="command-title-row">
                <span class="command-title" :title="row.title">{{ row.title }}</span>
                <span v-if="row.category === 'plugin'" class="command-tag">
                  {{ kinds[row.ruleKind] ?? row.ruleKind }}
                </span>
                <span v-if="!row.enabled" class="command-tag warn">已停用</span>
                <span v-else-if="!row.available" class="command-tag warn">来源已停用</span>
                <kbd v-if="row.shortcut" class="command-kbd">{{ row.shortcut }}</kbd>
              </div>
              <div class="command-source" :title="row.source">{{ row.source }}</div>
              <div v-if="row.aliases.length" class="command-aliases">别名：{{ row.aliases.join(" · ") }}</div>
            </div>
            <div class="command-actions">
              <button type="button" class="action-icon-btn" title="编辑别名" aria-label="编辑别名" :disabled="saving" @click="editAliases(row)">
                <svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
                  <path d="M12 20h9" /><path d="M16.5 3.5a2.121 2.121 0 0 1 3 3L7 19l-4 1 1-4Z" />
                </svg>
              </button>
              <button v-if="row.shortcutSupported" type="button" class="action-icon-btn"
                title="设置全局快捷键" aria-label="设置全局快捷键"
                :disabled="saving || ((!row.available || !row.enabled) && !row.shortcut)"
                @click="$emit('shortcut', {
                  commandId: row.id, title: row.title, shortcut: row.shortcut, copySelection: row.copySelection,
                  clipboardShortcut: ['regex', 'over', 'img', 'files'].includes(row.ruleKind),
                  selectionShortcut: ['regex', 'over'].includes(row.ruleKind),
                })">
                <svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
                  <rect x="2" y="5" width="20" height="14" rx="2" /><path d="M6 9h.01M10 9h.01M14 9h.01M18 9h.01M8 15h8" />
                </svg>
              </button>
              <button type="button" class="action-icon-btn" :class="{ 'is-disabled': !row.enabled }"
                :title="row.enabled ? '停用指令' : '启用指令'" :aria-label="row.enabled ? '停用指令' : '启用指令'"
                :disabled="saving" @click="toggle(row)">
                <svg v-if="row.enabled" width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
                  <circle cx="12" cy="12" r="9" /><path d="M4.93 4.93l14.14 14.14" />
                </svg>
                <svg v-else width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
                  <path d="M20 6L9 17l-5-5" />
                </svg>
              </button>
            </div>
          </div>
        </div>

        <nav v-if="catalog?.pages > 1" class="setting-control command-pages" aria-label="指令分页">
          <button type="button" class="control-btn" :disabled="loading || catalog.page <= 1" @click="load(catalog.page - 1)">上一页</button>
          <span class="setting-desc">第 {{ catalog.page }} / {{ catalog.pages }} 页</span>
          <button type="button" class="control-btn" :disabled="loading || catalog.page >= catalog.pages" @click="load(catalog.page + 1)">下一页</button>
        </nav>
      </div>
    </div>
  </section>
</template>

<style scoped>
.all-commands-container {
  display: flex;
  height: 100%;
  background: var(--bg-color);
}

.sources-panel {
  width: 184px;
  flex-shrink: 0;
  border-right: 1px solid var(--divider-color);
  display: flex;
  flex-direction: column;
  min-height: 0;
}

.panel-header {
  height: 52px;
  padding: 0 16px;
  border-bottom: 1px solid var(--divider-color);
  display: flex;
  align-items: center;
  flex-shrink: 0;
}

.panel-header h3 {
  margin: 0;
  font-size: 14px;
  font-weight: 600;
  color: var(--text-color);
}

.sources-list {
  flex: 1;
  min-height: 0;
  overflow-y: auto;
  padding: 8px;
}

.section-divider {
  margin: 6px 0 6px;
  padding: 0 10px;
  font-size: 11px;
  font-weight: 600;
  color: var(--text-secondary);
  letter-spacing: 0.4px;
}

.source-item {
  width: 100%;
  display: flex;
  align-items: center;
  gap: 8px;
  padding: 9px 10px;
  margin-bottom: 4px;
  border-radius: 8px;
  color: var(--text-color);
  font-size: 13px;
  text-align: left;
  transition: all 0.2s ease;
}

.source-icon {
  display: inline-flex;
  align-items: center;
  justify-content: center;
  color: var(--text-secondary);
  flex-shrink: 0;
}

.source-item.active .source-icon {
  color: var(--primary-color);
}

.source-item:hover {
  background: var(--hover-bg);
}

.source-item.active {
  background: var(--active-bg);
  color: var(--primary-color);
  font-weight: 500;
}

.source-name {
  flex: 1;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}

.source-badge {
  padding: 1px 7px;
  font-size: 11px;
  background: color-mix(in srgb, var(--primary-color) 16%, transparent);
  color: var(--primary-color);
  border-radius: 10px;
}

.commands-panel {
  flex: 1;
  min-width: 0;
  min-height: 0;
  display: flex;
  flex-direction: column;
}

.commands-panel .panel-header {
  justify-content: center;
}

.commands-content {
  flex: 1;
  min-height: 0;
  overflow-y: auto;
  padding: 16px 20px;
}

.command-list {
  display: flex;
  flex-direction: column;
  gap: 8px;
}

.command-card {
  display: flex;
  align-items: center;
  gap: 12px;
  padding: 10px 14px;
}

.command-card.disabled {
  opacity: 0.72;
}

.command-icon-wrap {
  width: 32px;
  height: 32px;
  flex-shrink: 0;
  display: flex;
  align-items: center;
  justify-content: center;
}

.command-icon {
  width: 32px;
  height: 32px;
  object-fit: contain;
  border-radius: 6px;
}

.command-icon-placeholder {
  width: 32px;
  height: 32px;
  border-radius: 6px;
  background: var(--primary-gradient);
  display: flex;
  align-items: center;
  justify-content: center;
  color: var(--text-on-primary);
  font-size: 13px;
  font-weight: 700;
}

.command-info {
  flex: 1;
  min-width: 0;
  display: flex;
  flex-direction: column;
  gap: 3px;
}

.command-title-row {
  display: flex;
  align-items: center;
  gap: 6px;
  min-width: 0;
}

.command-title {
  font-size: 14px;
  font-weight: 500;
  color: var(--text-color);
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}

.command-tag {
  font-size: 11px;
  padding: 1px 7px;
  border-radius: 10px;
  background: var(--control-bg);
  color: var(--text-secondary);
}

.command-tag.warn {
  color: var(--danger-color);
}

.command-kbd {
  padding: 2px 6px;
  border: 1px solid var(--control-border);
  border-radius: 4px;
  background: var(--control-bg);
  font: inherit;
  font-size: 11px;
}

.command-source,
.command-aliases {
  font-size: 12px;
  color: var(--text-secondary);
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}

.command-actions {
  display: flex;
  align-items: center;
  gap: 4px;
  flex-shrink: 0;
}

.action-icon-btn {
  display: inline-flex;
  align-items: center;
  justify-content: center;
  width: 28px;
  height: 28px;
  border-radius: 6px;
  color: var(--text-secondary);
  transition: background 0.15s ease, color 0.15s ease;
}

.action-icon-btn:not(:disabled):hover {
  background: var(--hover-bg);
  color: var(--primary-color);
}

.action-icon-btn.is-disabled {
  color: var(--primary-color);
}

.command-pages {
  justify-content: center;
  padding: 16px 0 4px;
}

.alias-editor {
  display: grid;
  gap: 8px;
  margin-bottom: 14px;
}

.alias-editor label {
  font-size: 13px;
  font-weight: 500;
}

.alias-editor textarea {
  padding: 8px 10px;
  color: var(--text-color);
  background: var(--control-bg);
  border: 1.5px solid var(--control-border);
  border-radius: 6px;
  font-size: 13px;
}

.alias-editor textarea:focus {
  outline: none;
  border-color: color-mix(in srgb, var(--primary-color), black 15%);
  background: var(--active-bg);
}
</style>
