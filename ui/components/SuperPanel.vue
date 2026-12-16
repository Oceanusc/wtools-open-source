<!-- Ported from ZTools (MIT), a4d0459: src/renderer/src/components/SuperPanel.vue. -->

<script setup>
import { computed, nextTick, onBeforeUnmount, onMounted, ref } from "vue";
import Draggable from "vuedraggable";
import appIcon from "../assets/mark.png";
import MenuActionIcon from "./MenuActionIcon.vue";
import { panelHost } from "../host/panel";
import { useIconSource } from "../shared/useIconSource";
import { applyAppearance, loadAppearance, applyMaterial, loadMaterial } from "../shared/theme.js";

const pinnedCommands = ref([]);
const input = ref(null);
const windowLabel = ref(null);
const contextMode = computed(() => Boolean(input.value || windowLabel.value));
const selectedIndex = ref(-1);
const panel = ref(null);
const busy = ref(false);
const notice = ref("");
const iconErrors = ref(new Set());
const iconSource = useIconSource();
const removeDialog = ref(null);
const removeIndex = ref(-1);
let revision = 0;
let latest = 0;
let unlisten;
let unlistenHidden;
let active = false;

function report(error) { notice.value = String(error); }

async function refresh(pinned = false) {
  if (!active) return;
  const id = ++latest;
  notice.value = "";
  try {
    const snapshot = await panelHost.snapshot(pinned);
    if (id !== latest) return;
    revision = snapshot.revision;
    input.value = snapshot.input;
    windowLabel.value = snapshot.windowLabel;
    pinnedCommands.value = snapshot.rows;
    iconErrors.value.clear();
    selectedIndex.value = snapshot.rows.length ? 0 : -1;
    nextTick(() => panel.value?.focus());
  } catch (error) { if (id === latest) report(error); }
}

function close() { return panelHost.close().catch(report); }
function showMainWindow() { return panelHost.showMain().catch(report); }

async function launch(index) {
  if (busy.value || index < 0) return;
  busy.value = true;
  try {
    const result = await panelHost.execute({ revision, index });
    notice.value = result.message || "";
  } catch (error) { report(error); }
  finally { busy.value = false; }
}

async function reorder({ oldIndex, newIndex }) {
  if (oldIndex === newIndex) return;
  busy.value = true;
  const keys = pinnedCommands.value.map(({ id }) => id);
  let errorMessage;
  try { await panelHost.reorder(revision, keys); }
  catch (error) { errorMessage = error; }
  await refresh(true);
  busy.value = false;
  if (errorMessage) report(errorMessage);
}

function handleContextMenu(index) {
  if (contextMode.value) return;
  removeIndex.value = index;
  removeDialog.value.showModal();
}

async function unpin() {
  const index = removeIndex.value;
  const confirmed = removeDialog.value.returnValue === "unpin";
  removeDialog.value.returnValue = "";
  if (!confirmed) return;
  try {
    await panelHost.unpin({ revision, index });
    await refresh(true);
  } catch (error) { report(error); }
}

function handleKeydown(event) {
  if (event.defaultPrevented || event.isComposing || removeDialog.value?.open) return;
  if (event.key === "Escape") { event.preventDefault(); close(); return; }
  if (!pinnedCommands.value.length || event.target.closest("button")) return;
  if (event.key === "Enter") { event.preventDefault(); launch(selectedIndex.value); return; }
  const step = contextMode.value ? 1 : 3;
  const movement = { ArrowDown: step, ArrowUp: -step, ArrowLeft: -1, ArrowRight: 1 }[event.key];
  if (movement == null) return;
  event.preventDefault();
  const length = pinnedCommands.value.length;
  selectedIndex.value = (selectedIndex.value + movement + length) % length;
  panel.value?.querySelector('[aria-selected="true"]')?.scrollIntoView({block:"nearest"});
}

onMounted(async () => {
  unlistenHidden = await panelHost.onHidden(() => {
    active = false;
    latest++;
    revision = 0;
    input.value = null;
    windowLabel.value = null;
    pinnedCommands.value = [];
    selectedIndex.value = -1;
    iconErrors.value.clear();
    notice.value = "";
    if (removeDialog.value?.open) removeDialog.value.close("");
  });
  unlisten = await panelHost.onOpen(() => {
    active = true;
    applyAppearance(loadAppearance());
    applyMaterial(loadMaterial());
    refresh();
  });
  await panelHost.ready().catch(report);
});
onBeforeUnmount(() => { unlisten?.(); unlistenHidden?.(); });
</script>

<template>
  <div ref="panel" class="super-panel" tabindex="-1" @keydown="handleKeydown">
    <div class="search-header" :class="{ 'pinned-header': !contextMode }">
      <button v-if="contextMode" class="header-menu-btn" type="button" title="返回固定列表" aria-label="返回固定列表"
        @click="refresh(true)">▦</button>
      <button v-else class="avatar-button" type="button" title="显示主搜索窗口" aria-label="显示主搜索窗口" @click="showMainWindow">
        <img :src="appIcon" class="header-avatar clickable" draggable="false" alt="" />
      </button>
      <span class="header-text" :title="input?.label || windowLabel">{{ input?.label || windowLabel || "超级面板" }}</span>
      <span class="header-spacer"></span>
      <button class="header-menu-btn compact-btn" type="button" aria-label="关闭面板" title="关闭面板" @click="close">×</button>
    </div>

    <Draggable v-if="!contextMode && pinnedCommands.length" v-model="pinnedCommands" item-key="id"
      class="pinned-grid" role="listbox" aria-label="固定项" :animation="150" @end="reorder">
      <template #item="{ element: cmd, index }">
        <div class="grid-item" :class="{ selected: index === selectedIndex }" role="option"
          :aria-selected="index === selectedIndex" :title="cmd.name" @click="launch(index)"
          @mouseenter="selectedIndex = index" @contextmenu.prevent="handleContextMenu(index)">
          <div class="command-icon-wrap grid-icon-wrap">
            <img v-if="(cmd.iconSources || cmd.icon) && !iconErrors.has(cmd.id)" :src="iconSource(cmd, 36)" class="grid-icon" draggable="false" alt="" @error="iconErrors.add(cmd.id)" />
            <div v-else class="grid-icon-placeholder">{{ cmd.name.charAt(0).toUpperCase() }}</div>
          </div>
          <span class="grid-name">{{ cmd.name }}</span>
        </div>
      </template>
    </Draggable>

    <div v-else-if="contextMode && pinnedCommands.length" class="search-list" role="listbox" aria-label="可用命令">
      <div v-for="(cmd, index) in pinnedCommands" :key="cmd.id" class="list-item" :class="{ selected: index === selectedIndex }"
        role="option" :aria-selected="index === selectedIndex" @click="launch(index)" @mouseenter="selectedIndex = index">
        <img v-if="(cmd.iconSources || cmd.icon) && !iconErrors.has(cmd.id)" :src="iconSource(cmd, 28)" class="list-icon" draggable="false" alt="" @error="iconErrors.add(cmd.id)" />
        <div v-else class="list-icon-placeholder">{{ cmd.name.charAt(0).toUpperCase() }}</div>
        <div class="list-info"><span class="list-name">{{ cmd.name }}</span><span class="list-desc">{{ cmd.subtitle }}</span></div>
      </div>
    </div>

    <div v-else class="empty-state"><span class="empty-text">{{ input ? "暂无匹配的剪贴板操作" : "暂无固定项目" }}</span></div>
    <p v-if="notice" class="notice" role="status">{{ notice }}</p>
    <dialog ref="removeDialog" aria-label="取消固定" @close="unpin">
      <p>从超级面板取消固定？</p>
      <form method="dialog" class="dialog-actions">
        <button type="submit" class="control-btn with-action-icon" value="cancel"><MenuActionIcon name="cancel" />取消</button>
        <button type="submit" class="control-btn with-action-icon" value="unpin"><MenuActionIcon name="unpin" />取消固定</button>
      </form>
    </dialog>
  </div>
</template>

<style scoped>

.super-panel {
  width: 100%;
  height: 100vh;
  display: flex;
  flex-direction: column;
  background: var(--bg-color);
  border-radius: 10px;
  overflow: hidden;
  outline: none;
  user-select: none;
}

/* ========== 头部 ========== */
.search-header {
  display: flex;
  align-items: center;
  gap: 8px;
  padding: 8px 12px;
  border-bottom: 1px solid var(--divider-color);
  flex-shrink: 0;
}

.header-menu-btn {
  width: 24px;
  height: 24px;
  display: flex;
  align-items: center;
  justify-content: center;
  border-radius: 6px;
  cursor: pointer;
  color: var(--text-secondary);
  transition: all 0.15s;
  flex-shrink: 0;
}

.header-menu-btn:hover {
  background: var(--hover-bg);
  color: var(--text-color);
}

.header-actions {
  display: flex;
  align-items: center;
  gap: 2px;
}

.compact-btn {
  width: 22px;
  height: 22px;
  border-radius: 4px;
}

.header-avatar {
  width: 24px;
  height: 24px;
  border-radius: 50%;
  object-fit: cover;
  flex-shrink: 0;
}

.clickable {
  cursor: pointer;
  transition: opacity 0.15s;
}

.clickable:hover {
  opacity: 0.7;
}

.header-avatar-placeholder {
  width: 24px;
  height: 24px;
  border-radius: 50%;
  background: var(--primary-gradient);
  display: flex;
  align-items: center;
  justify-content: center;
  color: var(--text-on-primary);
  font-size: 13px;
  font-weight: bold;
  flex-shrink: 0;
}

.header-text {
  font-size: 13px;
  font-weight: 500;
  color: var(--text-secondary);
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}

/* ========== 宫格模式 ========== */
.pinned-grid {
  display: grid;
  grid-template-columns: repeat(3, 1fr);
  align-content: start;
  gap: 2px;
  padding: 8px;
  overflow-y: auto;
  flex: 1;
  min-height: 0;
}

.grid-item {
  display: flex;
  flex-direction: column;
  align-items: center;
  padding: 10px 4px 8px;
  border-radius: 8px;
  cursor: pointer;
  transition: background-color 0.15s;
  overflow: hidden;
  min-height: 80px;
  height: fit-content;
}

.grid-item:hover,
.grid-item.selected {
  background: var(--hover-bg);
}

.grid-item.selected {
  background: var(--active-bg);
}

.command-icon-wrap {
  position: relative;
  flex-shrink: 0;
}

.grid-icon-wrap {
  width: 36px;
  height: 36px;
  margin-bottom: 6px;
}

.list-icon-wrap {
  width: 28px;
  height: 28px;
}

/* 与主搜索宫格保持相同的 DEV 角标尺寸、颜色和位置。 */
.app-dev-badge {
  position: absolute;
  right: -4px;
  bottom: -4px;
  display: inline-flex;
  min-width: 18px;
  align-items: center;
  justify-content: center;
  border: 1px solid var(--bg-color);
  border-radius: 999px;
  background: #389e0d;
  color: var(--text-on-primary);
  font-size: 8px;
  font-weight: 700;
  line-height: 1;
  padding: 2px 4px;
}

.grid-icon {
  width: 36px;
  height: 36px;
  border-radius: 8px;
  flex-shrink: 0;
  object-fit: contain;
}

.grid-icon-placeholder {
  width: 36px;
  height: 36px;
  border-radius: 8px;
  background: var(--primary-gradient);
  display: flex;
  align-items: center;
  justify-content: center;
  color: var(--text-on-primary);
  font-size: 16px;
  font-weight: bold;
  flex-shrink: 0;
}

.grid-name {
  font-size: 11px;
  font-weight: 500;
  pointer-events: none; /* 防止拖动时文字阻碍拖动 */
  line-height: 14px;
  color: var(--text-color);
  text-align: center;
  width: 100%;
  padding: 0 2px;
  min-height: 28px;
  display: -webkit-box;
  -webkit-box-orient: vertical;
  -webkit-line-clamp: 2;
  line-clamp: 2;
  overflow: hidden;
  word-break: break-all;
  flex-shrink: 0;
}

/* 槽位动画只移动容器，合并提示单独缩放图标。 */
.grid-item {
  touch-action: none;
}

/* ========== 列表模式 ========== */
.search-list {
  display: flex;
  flex-direction: column;
  gap: 1px;
  padding: 6px;
  overflow-y: auto;
  flex: 1;
}

.list-item {
  display: flex;
  align-items: center;
  gap: 10px;
  padding: 8px 10px;
  border-radius: 6px;
  cursor: pointer;
  transition: background-color 0.15s;
  flex-shrink: 0;
}

.list-item:hover,
.list-item.selected {
  background: var(--hover-bg);
}

.list-item.selected {
  background: var(--active-bg);
}

.list-icon {
  width: 28px;
  height: 28px;
  border-radius: 6px;
  flex-shrink: 0;
  object-fit: contain;
}

.list-icon-placeholder {
  width: 28px;
  height: 28px;
  border-radius: 6px;
  background: var(--primary-gradient);
  display: flex;
  align-items: center;
  justify-content: center;
  color: var(--text-on-primary);
  font-size: 13px;
  font-weight: bold;
  flex-shrink: 0;
}

.list-info {
  flex: 1;
  min-width: 0;
  display: flex;
  flex-direction: column;
  gap: 2px;
}

.list-name {
  font-size: 13px;
  font-weight: 500;
  color: var(--text-color);
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}

.list-desc {
  font-size: 11px;
  color: var(--text-secondary);
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}

/* ========== 空状态和加载状态 ========== */
.empty-state,
.loading-state {
  display: flex;
  align-items: center;
  justify-content: center;
  height: 100%;
  min-height: 100px;
  grid-column: 1 / -1;
}

.empty-text,
.loading-text {
  font-size: 13px;
  color: var(--text-secondary);
}

/* ========== 标题栏间距 ========== */
.header-spacer {
  flex: 1;
}


.avatar-button { display: flex; padding: 0; }
.search-header { position: relative; }
</style>
