<script setup>
import { computed, nextTick, ref, shallowReactive, watch } from "vue";
import { createHistoryPreviews } from "../launcher/historyPreviews.js";
import { launcherHost } from "../host/launcher";
import icons from "../assets/ztools-icons.js";

const props = defineProps({
  revision: Number,
  rows: { type: Array, required: true },
  filter: { type: String, required: true },
  historyCount: { type: Number, required: true },
  loading: Boolean,
});
const query = defineModel({ type: String, default: "" });
const emit = defineEmits(["filter", "action", "menu", "close", "clear"]);

const filters = [
  { value: "all", label: "全部" },
  { value: "text", label: "文本" },
  { value: "image", label: "图像" },
  { value: "file", label: "文件" },
  { value: "favorites", label: "收藏" },
];
const kinds = { text: "文本", image: "图像", file: "文件" };
const input = ref(null);
const list = ref(null);
const activeId = ref(null);
const chosen = ref(new Set());
const expanded = ref(new Set());
const records = computed(() => props.rows.flatMap((row, index) =>
  row.history ? [shallowReactive({ ...row.history, index, kind: row.kind, title: row.title })] : []));
const cursor = computed(() => records.value.findIndex(({ id }) => id === activeId.value));
const active = computed(() => records.value[cursor.value]);
const selection = computed(() => records.value.filter(({ id }) => chosen.value.has(id)));
const targets = computed(() => selection.value.length ? selection.value : active.value ? [active.value] : []);
const allFavorite = computed(() => targets.value.length > 0 && targets.value.every(({ favorite }) => favorite));
const canAct = computed(() => !props.loading && targets.value.length > 0);
const dateFormat = new Intl.DateTimeFormat("zh-CN", { dateStyle: "medium", timeStyle: "short" });
let anchorId;
let press;
let ignoreClick = false;

watch(records, (next, previous) => {
  press = null;
  const ids = new Set(next.map(({ id }) => id));
  chosen.value = new Set([...chosen.value].filter((id) => ids.has(id)));
  expanded.value = new Set([...expanded.value].filter((id) => ids.has(id)));
  if (!ids.has(activeId.value)) {
    const oldIndex = previous?.findIndex(({ id }) => id === activeId.value) ?? 0;
    activeId.value = next[Math.max(0, Math.min(next.length - 1, oldIndex))]?.id ?? null;
  }
}, { immediate: true });

const previews = createHistoryPreviews(launcherHost.historyPreview, () => props.revision);
function loadPreview(record) {
  if (!props.loading) previews.request(record);
}

// A new search owns new record objects. Late replies cannot update the next list.
watch([records, () => props.loading, list], ([items, loading, root], _, cleanup) => {
  if (loading || !root) return;
  const observer = new IntersectionObserver((entries) => {
    for (const entry of entries) {
      const item = items[Number(entry.target.dataset.imageIndex)];
      if (!item || items !== records.value) continue;
      if (entry.isIntersecting) loadPreview(item);
      else if (!expanded.value.has(item.id)) previews.cancel(item);
    }
  }, { root, rootMargin: "120px" });
  cleanup(() => {
    observer.disconnect();
    previews.clear();
  });
  for (const element of root.querySelectorAll("[data-image-index]")) observer.observe(element);
  for (const item of items) {
    if (expanded.value.has(item.id)) loadPreview(item);
  }
}, { flush: "post" });

function togglePreview(record) {
  toggle(expanded, record.id);
  if (expanded.value.has(record.id)) loadPreview(record);
}

function resetSelection() {
  press = null;
  chosen.value = new Set();
  expanded.value = new Set();
  activeId.value = null;
  anchorId = null;
  if (list.value) list.value.scrollTop = 0;
}

watch(query, resetSelection, { flush: "sync" });

function focus() {
  list.value?.focus({ preventScroll: true });
}

function changeFilter(filter, tabHasFocus = false) {
  if (props.filter === filter) return;
  resetSelection();
  emit("filter", filter);
  if (tabHasFocus) nextTick(() => document.getElementById(`clipboard-tab-${filter}`)?.focus());
  else focus();
}

function select(record, range = false) {
  const anchor = records.value.findIndex(({ id }) => id === (anchorId ?? activeId.value));
  activeId.value = record.id;
  if (range && anchor >= 0) {
    chosen.value = new Set(records.value.slice(Math.min(anchor, cursor.value), Math.max(anchor, cursor.value) + 1)
      .map(({ id }) => id));
    anchorId = records.value[anchor].id;
  } else {
    chosen.value = new Set([record.id]);
    anchorId = record.id;
  }
  focus();
}

function toggle(set, id) {
  const next = new Set(set.value);
  if (!next.delete(id)) next.add(id);
  set.value = next;
}

function move(step) {
  if (!records.value.length || props.loading) return;
  const position = Math.max(0, Math.min(records.value.length - 1, cursor.value + step));
  activeId.value = records.value[position].id;
  focus();
  nextTick(() => document.getElementById(`clipboard-record-${activeId.value}`)
    ?.scrollIntoView({ block: "nearest" }));
}

function action(operation, items = targets.value) {
  if (!props.loading && items.length) emit("action", operation, items.map(({ index }) => index));
}

function onClick(event, record) {
  if (ignoreClick || props.loading) return;
  if (event.detail === 1 || !chosen.value.has(record.id)) select(record, event.shiftKey);
}

function onMenu(record) {
  if (props.loading) return;
  if (chosen.value.has(record.id)) activeId.value = record.id;
  else select(record);
  focus();
  emit("menu", record.index);
}

function applyMenu(index, operation) {
  if (active.value?.index === index) action(operation);
}

function pointerDown(event, record) {
  ignoreClick = false;
  if (event.button !== 0 || event.pointerType !== "mouse" || record.kind === "text" || props.loading) return;
  press = { id: event.pointerId, x: event.screenX, y: event.screenY, record };
  event.currentTarget.setPointerCapture(event.pointerId);
}

function pointerMove(event) {
  if (!press || press.id !== event.pointerId || !(event.buttons & 1)
      || Math.hypot(event.screenX - press.x, event.screenY - press.y) < 6) return;
  const { record } = press;
  press = null;
  ignoreClick = true;
  event.currentTarget.releasePointerCapture(event.pointerId);
  if (!chosen.value.has(record.id)) select(record, event.shiftKey);
  action("drag", targets.value.filter(({ kind }) => kind !== "text"));
}

function pointerEnd() {
  press = null;
}

function onKeydown(event) {
  if (event.defaultPrevented || event.isComposing || event.keyCode === 229) return;
  const { key, ctrlKey, metaKey, altKey, shiftKey } = event;
  const searching = event.target === input.value;
  const browsing = event.target === list.value;
  const tab = event.target.getAttribute("role") === "tab";
  if (event.keyCode === 229) {
    if (!searching) input.value?.focus();
    return;
  }
  if ((ctrlKey || metaKey) && !altKey && key.toLowerCase() === "c") {
    if (searching && input.value.selectionStart !== input.value.selectionEnd) return;
    event.preventDefault();
    if (!event.repeat) action("copy");
    return;
  }
  if (ctrlKey || metaKey || altKey) return;

  if (key === "Escape" && (searching || query.value)) {
    event.preventDefault();
    query.value = "";
    focus();
  } else if (key === "ArrowUp" || key === "ArrowDown"
      || (key === "Tab" && browsing && (shiftKey ? cursor.value > 0 : cursor.value < records.value.length - 1))) {
    event.preventDefault();
    if (browsing) move(key === "ArrowUp" || shiftKey && key === "Tab" ? -1 : 1);
    else focus();
  } else if (!searching && (key === "ArrowLeft" || key === "ArrowRight" || key === "Tab" && tab)) {
    const step = key === "ArrowLeft" || key === "Tab" && shiftKey ? -1 : 1;
    const index = filters.findIndex(({ value }) => props.filter === value) + step;
    if (key === "Tab" && !filters[index]) return;
    const next = filters[(index + filters.length) % filters.length];
    event.preventDefault();
    changeFilter(next.value, tab);
  } else if (key === " " && browsing) {
    event.preventDefault();
    if (active.value && !event.repeat && !props.loading) {
      toggle(chosen, active.value.id);
      anchorId = active.value.id;
    }
  } else if (key === "Enter" && (browsing || searching)) {
    event.preventDefault();
    if (!event.repeat) action("paste");
  } else if (key === "Delete" && !searching) {
    event.preventDefault();
    if (!event.repeat) action("remove");
  } else if (!searching && (key === "/" || /^[\p{L}\p{N}]$/u.test(key))) {
    event.preventDefault();
    if (key !== "/") query.value += key;
    input.value?.focus();
    nextTick(() => input.value?.setSelectionRange(query.value.length, query.value.length));
  }
}

function displayTime(time) {
  const minutes = Math.max(0, Math.floor((Date.now() - time) / 60000));
  if (minutes === 0) return "刚刚";
  if (minutes < 60) return `${minutes} 分钟前`;
  if (minutes < 1440) return `${Math.floor(minutes / 60)} 小时前`;
  return dateFormat.format(time);
}

defineExpose({ focus, applyMenu });
</script>

<template>
  <section class="clipboard-history" aria-label="剪贴板历史" @keydown="onKeydown">
    <header class="clipboard-heading">
      <button type="button" class="back-button" aria-label="返回启动器" title="返回启动器"
        @click="emit('close')"><span class="clipboard-icon" aria-hidden="true" v-html="icons.back"></span></button>
      <h1><span class="clipboard-icon" aria-hidden="true" v-html="icons.clipboard"></span>剪贴板历史</h1>
      <div class="clipboard-search">
        <input ref="input" v-model="query" type="text" aria-label="搜索剪贴板历史" placeholder="搜索剪贴板历史"
          autocomplete="off" spellcheck="false" maxlength="65536" />
        <kbd aria-hidden="true">/</kbd>
      </div>
    </header>
    <div class="clipboard-tabs" role="tablist" aria-label="记录类型">
      <button v-for="{ value, label } in filters" :id="`clipboard-tab-${value}`" :key="value" type="button"
        role="tab" :aria-selected="filter === value" aria-controls="clipboard-history-panel"
        :tabindex="filter === value ? 0 : -1" @click="changeFilter(value, true)">{{ label }}</button>
    </div>
    <div id="clipboard-history-panel" class="clipboard-panel" role="tabpanel" :aria-labelledby="`clipboard-tab-${filter}`">
      <div ref="list" class="clipboard-list" role="listbox" tabindex="0" aria-label="剪贴板记录"
        aria-multiselectable="true" :aria-busy="loading"
        :aria-activedescendant="active ? `clipboard-record-${active.id}` : undefined">
        <div v-for="record in records" :id="`clipboard-record-${record.id}`" :key="record.id" class="clipboard-record"
          :data-image-index="record.kind === 'image' && record.deferred ? record.index : undefined"
          :class="{ current: record.id === activeId, chosen: chosen.has(record.id), draggable: record.kind !== 'text' }"
          role="option" :aria-selected="chosen.has(record.id)" @click="onClick($event, record)"
          @dblclick="!ignoreClick && !$event.shiftKey && action('paste', [record])"
          @contextmenu.prevent="onMenu(record)" @pointerdown="pointerDown($event, record)"
          @pointermove="pointerMove" @pointerup="pointerEnd" @pointercancel="pointerEnd" @dragstart.prevent>
          <div class="record-meta">
            <span>{{ kinds[record.kind] }} <span v-if="record.favorite" class="favorite" aria-label="已收藏">★</span></span>
            <time :datetime="new Date(record.createdAt).toISOString()" :title="dateFormat.format(record.createdAt)">
              {{ displayTime(record.createdAt) }}
            </time>
          </div>
          <p v-if="record.text" class="record-text" :class="{ expanded: expanded.has(record.id) }">{{ record.text }}</p>
          <ul v-else-if="record.files?.length" class="record-files">
            <li v-for="(name, index) in (expanded.has(record.id) ? record.files : record.files.slice(0, 4))"
              :key="index" :title="name">{{ name }}</li>
          </ul>
          <img v-else-if="record.image" :src="record.image" alt="剪贴板图像预览" class="record-image"
            :class="{ expanded: expanded.has(record.id) }" draggable="false" loading="lazy" />
          <p v-else class="record-text">{{ record.title }}</p>
          <div class="record-meta record-footer">
            <span>{{ record.size }}{{ record.failed && record.deferred ? " · 预览加载失败" : "" }}</span>
            <button v-if="record.deferred || record.image || record.files?.length > 4 || record.text?.length > 120
                || record.text?.split('\n').length > 3" type="button" class="expand-button" tabindex="-1"
              :aria-expanded="expanded.has(record.id)" @pointerdown.stop @dblclick.stop
              @click.stop="togglePreview(record)">{{ expanded.has(record.id) ? '收起' : '展开' }}</button>
          </div>
        </div>
        <p v-if="!records.length" class="clipboard-empty">
          {{ loading ? '正在读取记录…' : query.trim() ? '没有匹配的记录' : filter === 'favorites' ? '暂无收藏' : '暂无剪贴板记录' }}
        </p>
      </div>
    </div>
    <footer class="clipboard-actions">
      <span class="clipboard-count" aria-live="polite">
        {{ selection.length ? `已选 ${selection.length} 项` : `${records.length} 条记录` }}
      </span>
      <button type="button" class="clear-button" :disabled="loading || !historyCount" @click="emit('clear')">清空当前类型</button>
      <button type="button" :disabled="!canAct" @click="action(allFavorite ? 'unfavorite' : 'favorite')">
        {{ allFavorite ? '取消收藏' : '收藏' }}
      </button>
      <button type="button" :disabled="!canAct" @click="action('copy')">复制</button>
      <button type="button" class="paste-button" :disabled="!canAct" @click="action('paste')">粘贴到原窗口</button>
    </footer>
  </section>
</template>

<style scoped>
.clipboard-history {
  display: grid;
  grid-template-rows: auto auto minmax(0, 1fr) auto;
  width: 100%;
  height: 100%;
  padding: 0 16px;
  user-select: none;
}

.clipboard-heading, .clipboard-actions, .record-meta { display: flex; align-items: center; }
.clipboard-heading { gap: 12px; padding: 14px 0 10px; }
.clipboard-heading h1 { display: flex; align-items: center; gap: 7px; margin: 0; font-size: 17px; white-space: nowrap; }
.clipboard-icon { display: grid; width: 20px; height: 20px; color: var(--primary-color); }
.clipboard-icon :deep(svg) { width: 100%; height: 100%; }
.clipboard-search { position: relative; flex: 1; min-width: 0; margin-left: 8px; }
.clipboard-search input {
  width: 100%;
  height: 36px;
  padding: 0 36px 0 12px;
  border-radius: 8px;
  border: 1px solid var(--divider-color);
  background: var(--control-bg);
  color: var(--text-color);
  user-select: text;
}
.clipboard-search kbd {
  position: absolute;
  right: 9px;
  top: 8px;
  padding: 0 5px;
  border: 1px solid var(--divider-color);
  border-radius: 4px;
  color: var(--text-secondary);
  pointer-events: none;
}
.clipboard-tabs { display: flex; gap: 4px; padding-bottom: 9px; overflow-x: auto; }
.clipboard-history button {
  padding: 6px 10px;
  border: 1px solid transparent;
  border-radius: 7px;
  background: transparent;
  color: var(--text-secondary);
  white-space: nowrap;
}
.clipboard-history button:enabled { cursor: pointer; }
.clipboard-history button:enabled:hover, .clipboard-tabs button[aria-selected="true"] { background: var(--control-bg); color: var(--text-color); }
.clipboard-history button:focus-visible, .clipboard-search input:focus-visible {
  outline: 2px solid var(--primary-color);
  outline-offset: -2px;
}
.clipboard-tabs button[aria-selected="true"] { color: var(--primary-color); font-weight: 600; }
.clipboard-heading .back-button { padding: 7px; flex: none; }
.clipboard-panel { min-height: 0; }
.clipboard-list {
  height: 100%;
  overflow: auto;
  padding: 4px;
  border: 1px solid var(--divider-color);
  border-radius: 10px;
  background: var(--card-bg, var(--control-bg));
  outline: none;
}
.clipboard-record {
  margin-bottom: 4px;
  padding: 8px 12px;
  border-radius: 7px;
  border: 1px solid transparent;
  border-bottom-color: var(--divider-color);
  content-visibility: auto;
  contain-intrinsic-block-size: auto 84px;
  cursor: default;
}
.clipboard-record.draggable { cursor: grab; }
.clipboard-record:hover { background: var(--hover-bg); }
.clipboard-record.chosen { background: var(--active-bg); }
.clipboard-record.current { border-color: var(--primary-color); }
.record-meta { justify-content: space-between; gap: 8px; color: var(--text-secondary); font-size: 12px; }
.record-text, .record-files { margin: 6px 0; overflow-wrap: anywhere; line-height: 1.45; }
.record-text { white-space: pre-wrap; }
.record-text:not(.expanded) { display: -webkit-box; -webkit-box-orient: vertical; -webkit-line-clamp: 3; overflow: hidden; }
.record-files { padding-left: 20px; }
.record-image { display: block; max-width: 100%; max-height: 94px; margin: 6px 0; object-fit: contain; }
.record-image.expanded { max-height: 256px; }
.record-footer { min-height: 20px; }
.record-footer .expand-button { padding-block: 0; }
.favorite { color: var(--highlight-color); }
.clipboard-empty { padding: 32px 10px; text-align: center; color: var(--text-secondary); }
.clipboard-actions { gap: 6px; padding: 8px 0 10px; }
.clipboard-count { flex: 1; font-size: 12px; color: var(--text-secondary); }
.clipboard-actions button { border-color: var(--divider-color); }
.clipboard-actions .clear-button { border-color: transparent; }
.clipboard-actions .paste-button:enabled {
  border-color: var(--primary-color);
  background: color-mix(in srgb, var(--primary-color) 17%, transparent);
  color: var(--text-color);
  font-weight: 600;
}
.clipboard-actions button:disabled { opacity: 0.45; }
</style>
