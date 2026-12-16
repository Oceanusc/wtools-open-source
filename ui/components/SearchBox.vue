<!-- Ported from ZTools (MIT), a4d0459: src/renderer/src/components/search/SearchBox.vue. -->
<template>
  <div
    class="search-box"
    :class="{ 'is-compact': compact }"
    :style="{ height: `${mainWindowHeaderHeight}px` }"
    v-on="drag.events"
  >
    <div class="search-input-container">
      <!-- 输入框优先进入键盘焦点顺序，避免原生唤醒先聚焦关闭按钮。 -->
      <!-- 主搜索界面始终显示，插件模式下受 subInputVisible 控制 -->
      <div v-if="showInput" class="input-wrapper">
        <span ref="measureRef" class="measure-text"></span>
        <!-- 独立的占位符显示 -->
        <div v-if="!modelValue && !isComposing" class="placeholder-text">
          {{ currentPlaceholder }}
        </div>
        <input
          ref="inputRef"
          type="text"
          :value="modelValue"
          placeholder=""
          class="search-input"
          @input="onInput"
          @compositionstart="onCompositionStart"
          @compositionend="onCompositionEnd"
          role="combobox"
          aria-label="搜索"
          aria-autocomplete="list"
          aria-controls="results"
          :aria-expanded="hasResults"
          :aria-activedescendant="activeOption"
          autocomplete="off"
          spellcheck="false"
          maxlength="65536"
          @keydown.backspace="onBackspace"
          @keydown.enter="!isComposing && !$event.isComposing && $event.keyCode !== 229 && $emit('execute', $event)"
        />
      </div>
      <div v-if="pluginTitle" class="plugin-tag" :class="{ 'has-cmd': Boolean(pluginCmd) }">
        <div class="plugin-tag-left">
          <img :src="appIcon" class="plugin-tag-icon" alt="" draggable="false" />
          <span class="plugin-tag-title">{{ pluginTitle }}</span>
        </div>
        <span v-if="pluginCmd" class="plugin-tag-cmd">{{ pluginCmd }}</span>
        <button type="button" title="返回搜索" aria-label="返回搜索" class="plugin-tag-close" @click.stop="$emit('clear')">
          <svg width="10" height="10" viewBox="0 0 10 10" fill="none" aria-hidden="true">
            <path d="M1.5 1.5L8.5 8.5M8.5 1.5L1.5 8.5" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" />
          </svg>
        </button>
      </div>
      <!-- 粘贴的图片缩略图 -->
      <div v-if="pastedImage" class="pasted-image-thumbnail">
        <img :src="pastedImage" alt="粘贴的图片" />
      </div>
      <!-- 粘贴的文件显示 -->
      <div v-if="pastedFiles && pastedFiles.length > 0" class="pasted-files">
        <div class="file-icon">
          <svg
            width="16"
            height="16"
            viewBox="0 0 24 24"
            fill="none"
            xmlns="http://www.w3.org/2000/svg"
          >
            <path
              d="M13 2H6C5.46957 2 4.96086 2.21071 4.58579 2.58579C4.21071 2.96086 4 3.46957 4 4V20C4 20.5304 4.21071 21.0391 4.58579 21.4142C4.96086 21.7893 5.46957 22 6 22H18C18.5304 22 19.0391 21.7893 19.4142 21.4142C19.7893 21.0391 20 20.5304 20 20V9L13 2Z"
              stroke="currentColor"
              stroke-width="2"
              stroke-linecap="round"
              stroke-linejoin="round"
            />
            <path
              d="M13 2V9H20"
              stroke="currentColor"
              stroke-width="2"
              stroke-linecap="round"
              stroke-linejoin="round"
            />
          </svg>
        </div>
        <div class="file-info">
          <span class="file-name">{{ pastedFiles[0] }}</span>
          <span v-if="pastedFiles.length > 1" class="file-count">{{ pastedFiles.length }}</span>
        </div>
      </div>
      <!-- 粘贴的文本显示 -->
      <div v-if="pastedText" class="pasted-text" @click="handlePastedTextClick">
        <div class="text-icon">
          <svg
            width="16"
            height="16"
            viewBox="0 0 24 24"
            fill="none"
            xmlns="http://www.w3.org/2000/svg"
          >
            <path
              d="M14 2H6C5.46957 2 4.96086 2.21071 4.58579 2.58579C4.21071 2.96086 4 3.46957 4 4V20C4 20.5304 4.21071 21.0391 4.58579 21.4142C4.96086 21.7893 5.46957 22 6 22H18C18.5304 22 19.0391 21.7893 19.4142 21.4142C19.7893 21.0391 20 20.5304 20 20V8L14 2Z"
              stroke="currentColor"
              stroke-width="2"
              stroke-linecap="round"
              stroke-linejoin="round"
            />
            <path
              d="M14 2V8H20M16 13H8M16 17H8M10 9H8"
              stroke="currentColor"
              stroke-width="2"
              stroke-linecap="round"
              stroke-linejoin="round"
            />
          </svg>
        </div>
        <div class="text-info">
          <span class="text-content">{{ truncatedPastedText }}</span>
        </div>
      </div>
    </div>

    <div class="search-actions">
      <button type="button" class="avatar-wrapper is-default" title="设置中心" aria-label="设置中心"
        @click="$emit('settings')" @contextmenu.prevent="$emit('menu', $event)">
        <div class="avatar-container">
          <img v-if="avatarUrl" :src="avatarUrl" class="search-btn" alt="" draggable="false" />
          <AdaptiveIcon v-else :src="wtoolsMark" class="search-btn is-default" alt="" draggable="false" />
        </div>
      </button>
    </div>
  </div>
</template>

<script setup>
import { computed, nextTick, ref, watch } from "vue";
import appIcon from "../assets/mark.png";
import wtoolsMark from "../assets/wtools-mark.svg";
import AdaptiveIcon from "./AdaptiveIcon.vue";
import { useWindowDrag } from "../shared/useWindowDrag.js";

const props = defineProps({
  placeholder: String, context: Object, activeOption: String, hasResults: Boolean, compact: Boolean,
  pluginTitle: String, pluginCmd: String, avatarUrl: String, showInput: { type: Boolean, default: true },
});
const modelValue = defineModel({ type: String, default: "" });
const emit = defineEmits(["composing", "clear", "execute", "settings", "menu"]);
const inputRef = ref(null);
const measureRef = ref(null);
const isComposing = ref(false);
const mainWindowHeaderHeight = computed(() => props.compact ? 44 : 58);
const currentPlaceholder = computed(() => props.context ? "" : props.placeholder);
const pastedImage = computed(() => props.context?.preview);
const pastedFiles = computed(() => props.context?.files);
const pastedText = computed(() => props.context?.kind === "text" ? props.context.label : "");
const truncatedPastedText = pastedText;

function onInput(event) {
  const value = event.target.value;
  measureRef.value.textContent = value || currentPlaceholder.value;
  if (!isComposing.value && !event.isComposing) modelValue.value = value;
}

function onCompositionStart() { isComposing.value = true; emit("composing"); }
function onCompositionEnd(event) {
  isComposing.value = false;
  onInput(event);
}

function handlePastedTextClick() { inputRef.value?.focus(); }

function onBackspace(event) {
  if (isComposing.value || event.isComposing || event.keyCode === 229) return;
  if (!modelValue.value && props.context) {
    event.preventDefault();
    emit("clear");
  }
}

const drag = useWindowDrag(({ target }) => {
  if (target === inputRef.value) return !target.value && !isComposing.value;
  return !target.closest("input, button, .pasted-text, .pasted-files, .pasted-image-thumbnail");
});

defineExpose({ focus: () => inputRef.value?.focus({ preventScroll: true }) });
watch([modelValue, currentPlaceholder], () => nextTick(() => {
  if (measureRef.value) measureRef.value.textContent = modelValue.value || currentPlaceholder.value;
}), { immediate: true });
</script>

<style scoped>
.search-box {
  padding: 5px 12px;
  display: flex;
  align-items: center;
  gap: 8px;
  position: relative;
  overflow: hidden; /* 防止内容溢出 */
  width: 100%; /* 确保宽度不超过父容器 */
  z-index: 10; /* 确保在其他内容之上 */
  user-select: none; /* 禁止选取文本 */
  border-radius: 0; /* 组件本身不要圆角 */
  height: 58px;
}

.search-box.is-compact {
  padding-block: 3px;
  padding-inline: 8px;
}

.search-box.is-compact .measure-text,
.search-box.is-compact .placeholder-text,
.search-box.is-compact .search-input {
  font-size: 20px;
}

.search-box.is-compact .search-input {
  height: 38px;
}

.search-box.is-compact .pasted-image-thumbnail {
  width: 38px;
  height: 38px;
}

.search-box.is-compact .pasted-files,
.search-box.is-compact .pasted-text {
  height: 32px;
  padding-inline: 10px;
}


.search-box.is-compact .plugin-tag {
  height: 32px;
  border-radius: 16px;
  padding-right: 3px;
}

.search-box.is-compact .plugin-tag-left {
  height: 32px;
  gap: 5px;
  padding: 6px 7px;
}

.search-box.is-compact .plugin-tag.has-cmd .plugin-tag-left {
  padding-right: 18px;
}

.search-box.is-compact .plugin-tag-icon {
  width: 18px;
  height: 18px;
}

.search-box.is-compact .plugin-tag-title {
  font-size: 15px;
}

.search-box.is-compact .plugin-tag-cmd {
  font-size: 13px;
  padding-inline: 3px;
}

.search-box.is-compact .plugin-tag-close {
  width: 18px;
  height: 18px;
}

.search-box.is-compact .search-btn,
.search-box.is-compact .avatar-container {
  width: 36px;
  height: 36px;
}


.measure-text {
  position: absolute;
  white-space: pre;
  font-size: 25px;
  line-height: 1.3; /* 与 .search-input 保持一致 */
  font-family:
    -apple-system, BlinkMacSystemFont, 'Segoe UI', Roboto, 'Helvetica Neue', Arial, sans-serif;
  font-weight: inherit;
  letter-spacing: inherit;
  pointer-events: none;
  visibility: hidden;
  left: -9999px;
}

.placeholder-text {
  position: absolute;
  left: 0;
  color: #7a7a7a;
  font-size: 25px;
  font-weight: 400;
  line-height: 1.3;
  pointer-events: none;
  white-space: nowrap;
  overflow: hidden;
  text-overflow: ellipsis;
  max-width: 100%;
  font-family:
    -apple-system, BlinkMacSystemFont, 'Segoe UI', Roboto, 'Helvetica Neue', Arial, sans-serif;
}

/* 暗色模式下的 placeholder 颜色 */


.search-input {
  /* 移除 flex: 1，改为根据内容自动调整 */
  width: auto; /* 将由 JS 动态设置 */
  height: 48px;
  line-height: 1.3; /* 降低行高，使文本更紧凑 */
  font-size: 25px;
  border: none;
  outline: none;
  background: transparent;
  color: light-dark(#1f2328, var(--text-color));
  -webkit-app-region: no-drag;
  user-select: text; /* 允许选取文本 */
  font-family:
    -apple-system, BlinkMacSystemFont, 'Segoe UI', Roboto, 'Helvetica Neue', Arial, sans-serif;
}

/* 移除了原生 placeholder 样式，因为现在使用独立的占位符元素 */

.search-input-container {
  flex: 1;
  display: flex;
  align-items: center;
  gap: 8px;
  min-width: 0; /* 允许 flex 子元素缩小 */
  overflow: hidden; /* 防止内容溢出 */
  /* 不设置 no-drag，继承父元素的 drag，整个区域可拖动 */
}

/* 插件模式胶囊标签 */

.plugin-tag {
  display: inline-flex;
  align-items: center;
  border-radius: 20px;
  background: rgba(0, 0, 0, 0.06);
  flex-shrink: 0;
  max-width: 280px;
  overflow: hidden;
  -webkit-app-region: no-drag;
  user-select: none;
  transition: all 0.2s;
  cursor: default;
  padding-right: 4px;
}

.plugin-tag:hover {
  background: rgba(0, 0, 0, 0.09);
}

/* 有 cmd 时：右侧区域使用更淡的背景 */
.plugin-tag.has-cmd {
  background: rgba(0, 0, 0, 0.03);
}

.plugin-tag.has-cmd:hover {
  background: rgba(0, 0, 0, 0.05);
}

/* 左侧区域：icon + 标题 */
.plugin-tag-left {
  display: flex;
  align-items: center;
  gap: 6px;
  padding: 8px;
}

/* 有 cmd 时，左侧使用更深的背景 + 斜切右边缘 */
.plugin-tag.has-cmd .plugin-tag-left {
  background: rgba(0, 0, 0, 0.07);
  padding-right: 20px;
  clip-path: polygon(0 0, 100% 0, calc(100% - 10px) 100%, 0 100%);
}

.plugin-tag-icon {
  width: 20px;
  height: 20px;
  border-radius: 4px;
  flex-shrink: 0;
}

.plugin-tag-title {
  font-size: 16px;
  color: var(--text-color);
  font-weight: 600;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
  line-height: 1;
}

.plugin-tag-cmd {
  font-size: 14px;
  color: var(--text-color);
  font-weight: 600;
  padding: 0 4px;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
  max-width: 120px;
  line-height: 1;
  flex-shrink: 1;
  min-width: 0;
  opacity: 0.6;
}

.plugin-tag-close {
  display: flex;
  align-items: center;
  justify-content: center;
  width: 20px;
  height: 20px;
  border: none;
  background: transparent;
  border-radius: 50%;
  color: var(--text-color);
  opacity: 0.35;
  cursor: pointer;
  flex-shrink: 0;
  padding: 0;
  transition: all 0.15s;
}

.plugin-tag-close:hover {
  opacity: 0.7;
  background: rgba(0, 0, 0, 0.06);
}

.plugin-tag-close:active {
  transform: scale(0.9);
}

/* 暗色模式 */
@media (prefers-color-scheme: dark) {
  .plugin-tag {
    background: rgba(255, 255, 255, 0.08);
  }

  .plugin-tag:hover {
    background: rgba(255, 255, 255, 0.12);
  }

  .plugin-tag.has-cmd {
    background: rgba(255, 255, 255, 0.04);
  }

  .plugin-tag.has-cmd:hover {
    background: rgba(255, 255, 255, 0.06);
  }

  .plugin-tag.has-cmd .plugin-tag-left {
    background: rgba(255, 255, 255, 0.1);
  }

  .plugin-tag-close:hover {
    background: rgba(255, 255, 255, 0.1);
  }
}

.input-wrapper {
  /* 保持标签和粘贴内容显示在输入框左侧。 */
  order: 1;
  position: relative; /* 为占位符提供定位上下文 */
  flex: 1;
  min-width: 0;
  display: flex;
  align-items: center;
}

.pasted-image-thumbnail {
  position: relative;
  width: 48px;
  height: 48px;
  flex-shrink: 0; /* 图片缩略图不允许缩小，保持尺寸 */
  border-radius: 6px;
  overflow: hidden;
  border: 1px solid rgba(0, 0, 0, 0.15); /* 透明黑色描边 */
  box-shadow: 0 1px 3px rgba(0, 0, 0, 0.08);
  background: var(--control-bg); /* 添加背景色，图片未填满时显示 */
  display: flex;
  align-items: center;
  justify-content: center;
  -webkit-app-region: no-drag;
  user-select: none; /* 不可选取 */
}

.pasted-image-thumbnail img {
  max-width: 100%;
  max-height: 100%;
  width: auto;
  height: auto;
  object-fit: contain; /* 显示完整图片，不裁切 */
}

.pasted-files,
.pasted-text {
  position: relative;
  max-width: 200px;
  height: 36px;
  flex-shrink: 1; /* 允许缩小 */
  display: inline-flex; /* 改为inline-flex，内容自适应宽度 */
  align-items: center;
  gap: 8px;
  padding: 0 12px;
  border-radius: 6px;
  background: var(--control-bg);
  box-shadow: 0 1px 2px rgba(0, 0, 0, 0.05);
  -webkit-app-region: no-drag;
  user-select: none; /* 不可选取文本 */
}

/* 文件粘贴：实线描边（与图片一致） */
.pasted-files {
  border: 1px solid rgba(0, 0, 0, 0.15);
}

/* 文本粘贴：虚线描边，可点击 */
.pasted-text {
  border: 1px dashed rgba(0, 0, 0, 0.2);
  cursor: pointer;
  transition: all 0.2s;
}

.pasted-text:hover {
  background: var(--hover-bg);
  border-color: rgba(0, 0, 0, 0.3);
}

/* 暗色模式下使用透明白色描边（必须放在所有描边定义之后） */
@media (prefers-color-scheme: dark) {
  .pasted-image-thumbnail,
  .pasted-files {
    border-color: rgba(255, 255, 255, 0.15);
  }

  .pasted-text {
    border-color: rgba(255, 255, 255, 0.2);
  }

  .pasted-text:hover {
    border-color: rgba(255, 255, 255, 0.3);
  }
}

.file-icon,
.text-icon {
  display: flex;
  align-items: center;
  justify-content: center;
  flex-shrink: 0;
  color: var(--primary-color);
  opacity: 0.8;
}

.file-info,
.text-info {
  flex: 1;
  min-width: 0;
  display: flex;
  align-items: center;
  gap: 4px;
}

.file-name,
.text-content {
  font-size: 13px;
  font-weight: 500;
  color: var(--text-color);
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}

.file-count {
  font-size: 12px;
  font-weight: 600;
  color: var(--primary-color);
  background: color-mix(in srgb, var(--primary-color) 10%, transparent);
  padding: 2px 6px;
  border-radius: 10px;
  flex-shrink: 0;
}

.search-actions {
  display: flex;
  align-items: center;
  gap: 8px;
  flex-shrink: 0; /* 右侧按钮区域不允许缩小 */
  -webkit-app-region: no-drag; /* 头像区域不可拖动 */
}


.search-btn {
  width: 40px;
  height: 40px;
  border-radius: 50%;
  object-fit: cover;
  cursor: pointer;
  transition:
    transform 0.2s,
    border-radius 0.24s ease;
  -webkit-app-region: no-drag;
  /* 按钮不可拖动 */
  border: none;
  outline: none;
  position: relative;
  z-index: 1;
}

.search-btn:active {
  transform: scale(0.95);
}

.avatar-wrapper {
  position: relative;
  display: inline-flex;
  align-items: center;
  justify-content: center;
  gap: 6px;
}

.avatar-container {
  position: relative;
  width: 40px;
  height: 40px;
  display: flex;
  align-items: center;
  justify-content: center;
}


.search-btn.is-default {
  opacity: 1;
}


.placeholder-text { color: var(--search-placeholder, light-dark(#7a7a7a, #a1a1aa)); }
.input-wrapper { min-width: 0; }
.search-input { width: 100%; min-width: 0; }
.avatar-wrapper { padding: 0; }
</style>
