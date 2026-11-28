<script setup>
import { nextTick, onBeforeUnmount, onMounted, ref } from "vue";
import { launcherHost, listenLauncher } from "../host/launcher";
import { createShortcutRecorder, isShortcutClearKey } from "../shared/shortcutRecorder.js";

const props = defineProps({ refreshResults: { type: Function, required: true } });
const emit = defineEmits(["close", "notice"]);
const hotkey = defineModel("hotkey", { type: String, required: true });

const shortcutDialog = ref(null);
const shortcutTarget = ref(null);
const shortcutField = ref(null);
const shortcutInput = ref("");
const shortcutPreview = ref("");
const shortcutCopySelection = ref(false);
const shortcutError = ref("");
const shortcutSaving = ref(false);
const recorder = createShortcutRecorder();
let recording = false;
let unlisten;

function setRecording(enabled) {
  if (recording === enabled) return;
  recording = enabled;
  recorder.reset();
  shortcutPreview.value = "";
  launcherHost.setShortcutCapture(enabled).catch((error) => {
    if (recording && enabled) shortcutError.value = String(error);
  });
}

function capture(event, handle) {
  const result = handle(event);
  if (!result) return;
  event.preventDefault();
  if (result.preview !== undefined) shortcutPreview.value = result.preview;
  if (result.value !== undefined) shortcutInput.value = result.value;
  if (result.error !== undefined) shortcutError.value = result.error;
}

function close() {
  setRecording(false);
  emit("close");
}

function resetPreview() {
  recorder.reset();
  shortcutPreview.value = "";
}

onMounted(() => {
  unlisten = listenLauncher("launcher-shortcut-captured", (combination) => {
    if (!recording || !isOpen() || shortcutSaving.value) return;
    recorder.reset();
    shortcutPreview.value = "";
    shortcutInput.value = isShortcutClearKey(combination) ? "" : combination;
    shortcutError.value = "";
  });
  unlisten.catch(() => {});
});
onBeforeUnmount(() => {
  setRecording(false);
  unlisten?.then((stop) => stop()).catch(() => {});
});

function open(target = null) {
  shortcutTarget.value = target;
  shortcutCopySelection.value = Boolean(target?.copySelection);
  shortcutInput.value = target ? target.shortcut || ""
    : hotkey.value === "通过系统托盘呼出" ? "" : hotkey.value;
  shortcutError.value = "";
  shortcutDialog.value?.showModal();
  setRecording(true);
  focusRecorder();
}

function focusRecorder() {
  nextTick(() => {
    const field = shortcutField.value;
    if (!isOpen() || !field || shortcutSaving.value) return;
    field.focus({ preventScroll: true });
  });
}

async function saveShortcut(combination = shortcutInput.value) {
  if (shortcutSaving.value) return;
  shortcutSaving.value = true;
  shortcutError.value = "";
  try {
    const target = shortcutTarget.value;
    hotkey.value = await launcherHost.setShortcut({
      combination,
      revision: target?.revision ?? null,
      index: target?.index ?? null,
      commandId: target?.commandId ?? null,
      copySelection: target?.selectionShortcut ? shortcutCopySelection.value : null,
    });
    shortcutDialog.value?.close();
    await props.refreshResults(target);
    emit("notice", "快捷键已更新");
  } catch (error) {
    shortcutError.value = String(error);
    focusRecorder();
  } finally {
    shortcutSaving.value = false;
  }
}

function isOpen() {
  return Boolean(shortcutDialog.value?.open);
}

defineExpose({ open, isOpen, dismiss: () => shortcutDialog.value?.close() });
</script>

<template>
  <dialog ref="shortcutDialog" aria-labelledby="shortcut-title"
    @close="close">
    <h2 id="shortcut-title">{{ shortcutTarget ? shortcutTarget.title : "呼出快捷键" }}</h2>
    <form @submit.prevent="saveShortcut()">
      <label for="shortcut-input">全局快捷键</label>
      <input id="shortcut-input" ref="shortcutField" :value="shortcutPreview || shortcutInput" class="shortcut-input" type="text"
        placeholder="按下快捷键" aria-describedby="shortcut-instructions" readonly autofocus
        :disabled="shortcutSaving" @blur="resetPreview"
        @keydown="capture($event, recorder.keydown)" @keyup="capture($event, recorder.keyup)" />
      <p id="shortcut-instructions" class="setting-desc">按下组合键或连按两次修饰键。单按 Backspace 或 Delete 清空。</p>
      <label v-if="shortcutTarget?.selectionShortcut" class="setting-desc">
        <input v-model="shortcutCopySelection" type="checkbox" :disabled="shortcutSaving" /> 复制前台选中的文本
      </label>
      <p v-if="shortcutTarget?.clipboardShortcut && !shortcutCopySelection" class="setting-desc">触发时使用剪贴板中的内容匹配这条指令。</p>
      <p v-if="shortcutError" class="shortcut-error" role="alert">{{ shortcutError }}</p>
      <div class="dialog-actions">
        <button class="control-btn" type="button" :disabled="shortcutSaving" @click="saveShortcut('')">
          {{ shortcutTarget ? "清除" : "恢复默认" }}
        </button>
        <button class="control-btn" type="button" :disabled="shortcutSaving" @click="shortcutDialog?.close()">取消</button>
        <button class="control-btn" type="submit" :disabled="shortcutSaving || !!shortcutPreview || !shortcutInput.trim()">保存</button>
      </div>
    </form>
  </dialog>
</template>

<style scoped>
.shortcut-input {
  display: block;
  width: 100%;
  margin: 6px 0 14px;
  padding: 7px 10px;
  color: var(--text-color);
  background: var(--control-bg);
  border: 1px solid var(--border-color);
  border-radius: 5px;
}

.shortcut-error { overflow-wrap: anywhere; }
</style>
