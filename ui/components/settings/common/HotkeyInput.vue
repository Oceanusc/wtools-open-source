<!-- Ported from ZTools (MIT): internal-plugins/setting/src/components/common/HotkeyInput/HotkeyInput.vue -->
<script setup>
import { computed, onBeforeUnmount, onMounted, ref } from "vue";
import { launcherHost, listenLauncher } from "../../../host/launcher";
import { createShortcutRecorder, isShortcutClearKey } from "../../../shared/shortcutRecorder.js";

const props = defineProps({
  modelValue: { type: String, required: true },
  disabled: { type: Boolean, default: false },
  placeholder: { type: String, default: "点击录制快捷键" },
});

const emit = defineEmits(["change"]);
const recorder = createShortcutRecorder();
const isRecording = ref(false);
const previewText = ref("");
let unlisten = null;

const displayHotkey = computed(() => {
  if (isRecording.value) {
    return previewText.value || "请按下快捷键...";
  }
  return props.modelValue || props.placeholder;
});

function startRecording() {
  if (props.disabled || isRecording.value) return;
  isRecording.value = true;
  previewText.value = "";
  recorder.reset();
  launcherHost.setShortcutCapture(true).catch(() => {});
  window.addEventListener("keydown", handleKeyDown, true);
  window.addEventListener("keyup", handleKeyUp, true);
  window.addEventListener("blur", stopRecording);
}

function stopRecording() {
  if (!isRecording.value) return;
  isRecording.value = false;
  previewText.value = "";
  recorder.reset();
  launcherHost.setShortcutCapture(false).catch(() => {});
  window.removeEventListener("keydown", handleKeyDown, true);
  window.removeEventListener("keyup", handleKeyUp, true);
  window.removeEventListener("blur", stopRecording);
}

function commit(value) {
  stopRecording();
  emit("change", value);
}

function handleKeyDown(event) {
  if (!isRecording.value) return;
  if (event.key === "Escape") {
    event.preventDefault();
    event.stopPropagation();
    stopRecording();
    return;
  }
  const result = recorder.keydown(event);
  if (!result) return;
  event.preventDefault();
  event.stopPropagation();
  if (result.preview !== undefined) previewText.value = result.preview;
  if (result.value !== undefined) {
    commit(result.value);
  }
}

function handleKeyUp(event) {
  if (!isRecording.value) return;
  const result = recorder.keyup(event);
  if (!result) return;
  event.preventDefault();
  event.stopPropagation();
  if (result.preview !== undefined) previewText.value = result.preview;
  if (result.value !== undefined) {
    commit(result.value);
  }
}

onMounted(() => {
  unlisten = listenLauncher("launcher-shortcut-captured", (combination) => {
    if (!isRecording.value) return;
    commit(isShortcutClearKey(combination) ? "" : combination);
  });
  unlisten.catch(() => {});
});

onBeforeUnmount(() => {
  stopRecording();
  unlisten?.then((stop) => stop()).catch(() => {});
});
</script>

<template>
  <button
    type="button"
    class="hotkey-input"
    :class="{ recording: isRecording }"
    :disabled="disabled"
    :title="isRecording ? '按下快捷键组合，按 Esc 取消' : '点击录制快捷键'"
    @click="startRecording"
  >
    {{ displayHotkey }}
  </button>
</template>

<style scoped>
.hotkey-input {
  min-width: 156px;
  min-height: 34px;
  padding: 6px 16px;
  border: 1.5px solid var(--control-border);
  border-radius: 6px;
  background: var(--control-bg);
  color: var(--text-color);
  font-size: 13px;
  font-weight: 500;
  text-align: center;
  white-space: nowrap;
  cursor: pointer;
  transition: all 0.2s ease;
  user-select: none;
}

.hotkey-input:not(:disabled):hover {
  background: var(--hover-bg);
  border-color: color-mix(in srgb, var(--primary-color), black 15%);
}

.hotkey-input.recording {
  border-color: color-mix(in srgb, var(--primary-color), black 15%);
  background: var(--active-bg);
  color: var(--primary-color);
  animation: pulse 1.5s infinite;
}

@keyframes pulse {
  0%, 100% { opacity: 1; }
  50% { opacity: 0.7; }
}
</style>
