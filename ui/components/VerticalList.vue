<!-- Ported from ZTools (MIT), a4d0459. See licenses/ZTools-MIT.txt. -->
<template>
  <div
    v-if="apps.length > 0"
    class="vertical-list"
    :style="{
      '--launcher-list-row-height': LIST_ROW_HEIGHT + 'px',
      gap: LIST_ROW_GAP + 'px',
      paddingTop: visibleRange.start * LIST_ROW_STRIDE + 'px',
      paddingBottom: (apps.length - visibleRange.end) * LIST_ROW_STRIDE + 'px'
    }"
  >
    <div
      v-for="(app, index) in visibleApps"
      :key="app.id"
      class="list-item"
      :id="app.id"
      role="option"
      :aria-selected="index + visibleRange.start === selectedIndex"
      :class="{ selected: index + visibleRange.start === selectedIndex }"
      @click="$emit('select', app)"
      @contextmenu.prevent="$emit('contextmenu', app, $event)"
    >
      <div class="item-icon">
        <img v-if="app.iconSources || app.icon" :src="iconSource(app, 32) ?? undefined" alt="" draggable="false" />
        <span
          v-if="app.pluginName && isDevelopmentPluginName(app.pluginName)"
          class="item-dev-badge"
          >DEV</span
        >
      </div>
      <div class="item-content">
        <!-- eslint-disable-next-line vue/no-v-html -->
        <div class="item-title" v-html="getHighlightedName(app)"></div>
        <div v-if="getSubtitle(app)" class="item-subtitle">
          {{ getSubtitle(app) }}
        </div>
      </div>
      <div v-if="app.type === 'plugin'" class="item-badge">
        {{ app.pluginName || '插件' }}
      </div>
    </div>
  </div>
</template>

<script setup lang="ts">
import { computed } from 'vue'
import { LIST_ROW_GAP, LIST_ROW_HEIGHT, LIST_ROW_STRIDE, visibleListRange } from '../launcher/launcherList.js'
import type { Command } from '../shared/ztools-types'
import { useIconSource } from '../shared/useIconSource'
import { highlightMatch } from './highlight'
import { isDevelopmentPluginName } from '../shared/ztools-types'

interface Props {
  apps: Command[]
  selectedIndex?: number
  searchQuery?: string // 搜索查询（用于高亮）
  scrollTop?: number
}

const props = withDefaults(defineProps<Props>(), {
  selectedIndex: -1,
  searchQuery: '',
  scrollTop: 0
})

// 只挂载可见区域与预留行，完整结果仍供键盘导航使用。
const visibleRange = computed(() => visibleListRange(props.apps.length, props.scrollTop))
const visibleApps = computed(() => props.apps.slice(visibleRange.value.start, visibleRange.value.end))
const iconSource = useIconSource()

defineEmits<{
  (e: 'select', app: Command): void
  (e: 'contextmenu', app: Command, event: MouseEvent): void
}>()

/**
 * 将服务端高亮区间转换为显示名称的安全 HTML。
 * @param app 服务端显示项
 * @returns 高亮后的名称
 */
function getHighlightedName(app: Command): string {
  return highlightMatch(app.name, props.searchQuery, app.highlightRanges)
}

function getSubtitle(app: Command): string {
  if (app.pluginExplain) {
    return app.pluginExplain
  }

  if (app.type === 'direct' && app.subType !== 'system-setting' && app.path) {
    return app.path
  }

  return ''
}
</script>

<style scoped>
.vertical-list {
  display: flex;
  flex-direction: column;
}

.list-item {
  height: var(--launcher-list-row-height);
  box-sizing: border-box;
  flex-shrink: 0;
  display: flex;
  align-items: center;
  gap: 12px;
  padding: 8px 12px;
  border-radius: 6px;
  cursor: pointer;
  transition: background-color 0.15s;
  user-select: none;
}

.list-item:hover {
  background: var(--hover-bg);
}

.list-item.selected {
  background: var(--active-bg);
}

.item-icon {
  position: relative;
  flex-shrink: 0;
  width: 32px;
  height: 32px;
  display: flex;
  align-items: center;
  justify-content: center;
}

.item-icon img {
  width: 100%;
  height: 100%;
  object-fit: contain;
}

.item-dev-badge {
  position: absolute;
  right: -5px;
  bottom: -5px;
  display: inline-flex;
  min-width: 18px;
  align-items: center;
  justify-content: center;
  border: 1px solid var(--bg-color);
  border-radius: 999px;
  background: var(--highlight-color);
  color: var(--text-on-primary);
  font-size: 8px;
  font-weight: 700;
  line-height: 1;
  padding: 2px 4px;
}

.item-content {
  flex: 1;
  min-width: 0;
  display: flex;
  flex-direction: column;
  gap: 2px;
}

.item-title {
  font-size: 14px;
  font-weight: 500;
  color: var(--text-color);
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}

.item-subtitle {
  font-size: 12px;
  color: var(--text-secondary);
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}

.item-badge {
  flex-shrink: 0;
  padding: 2px 8px;
  border-radius: 4px;
  font-size: 11px;
  color: var(--text-secondary);
  background: var(--control-bg);
}

/* 高亮样式 */
.item-title :deep(mark.highlight) {
  background-color: transparent;
  color: var(--highlight-color);
  font-weight: 600;
}
</style>
