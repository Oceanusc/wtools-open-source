<script setup>
import { onBeforeUnmount, onMounted, ref } from "vue";
import { launcherHost } from "../../host/launcher";
import HotkeyInput from "./common/HotkeyInput.vue";
import LauncherWakeSettings from "./LauncherWakeSettings.vue";
import AppearanceSettings from "./general/AppearanceSettings.vue";
import SearchSettings from "./general/SearchSettings.vue";
import BehaviorSettings from "./general/BehaviorSettings.vue";
import SettingDropdown from "./common/SettingDropdown.vue";
import SuperPanelSettings from "./SuperPanelSettings.vue";

const props = defineProps({
  settings: { type: Object, required: true },
  hotkey: { type: String, required: true },
});
const emit = defineEmits(["hotkeyUpdated", "reload", "localCommands", "showLicense", "quit", "notice"]);

const terminalOptions = [
  { value: "default", label: "系统默认" },
  { value: "wt", label: "Windows Terminal" },
  { value: "powershell", label: "PowerShell" },
  { value: "cmd", label: "CMD" },
  { value: "custom", label: "自定义" },
];
const devToolsModeOptions = [
  { value: "detach", label: "独立窗口" },
  { value: "right", label: "靠右" },
  { value: "bottom", label: "靠下" },
  { value: "undocked", label: "独立窗口（可停靠）" },
];

const { general, generalSaving, saveGeneralSettings } = props.settings.general;
const {
  startupEnabled,
  startupBusy,
  startupError,
  loadStartup,
  saveStartup,
} = props.settings.startup;
const {
  retentionDays,
  savedRetentionDays,
  retentionSaving,
  retentionError,
  saveRetentionDays,
} = props.settings.clipboard;
const {
  updateVersion, checkingUpdate, installingUpdate, updateStatus, checkUpdate, installUpdate, openUpdatePage,
} = props.settings.updates;

const showHotkeyQuickActions = ref(false);
const hotkeySaving = ref(false);
const quickActionsRef = ref(null);
const hotkeyPresets = [
  { label: "Alt + Space", value: "Alt+Space" },
  { label: "Ctrl + Space", value: "Ctrl+Space" },
];
const defaultHotkey = "Alt+Space";

async function applyHotkey(combination) {
  if (hotkeySaving.value) return;
  hotkeySaving.value = true;
  try {
    const next = await launcherHost.setShortcut({
      combination,
      revision: null,
      index: null,
      commandId: null,
      copySelection: null,
    });
    emit("hotkeyUpdated", next);
    emit("notice", "快捷键已更新");
  } catch (error) {
    emit("notice", error, true);
  } finally {
    hotkeySaving.value = false;
  }
}

function selectHotkeyPreset(value) {
  showHotkeyQuickActions.value = false;
  return applyHotkey(value);
}

function handleQuickActionsOutside(event) {
  if (quickActionsRef.value && !quickActionsRef.value.contains(event.target)) {
    showHotkeyQuickActions.value = false;
  }
}

onMounted(() => {
  loadStartup();
  document.addEventListener("click", handleQuickActionsOutside);
});

onBeforeUnmount(() => {
  document.removeEventListener("click", handleQuickActionsOutside);
});

function report(...args) {
  emit("notice", ...args);
}
</script>

<template>
  <section class="content-panel general-settings" aria-label="通用设置">
    <div class="setting-group">
      <h3 class="setting-group-title">启动与快捷键</h3>
      <div class="setting-item">
        <label class="setting-label" for="startup-at-login">
          <span>开机自启</span>
          <span class="setting-desc">登录 Windows 后在后台启动 WTools，可用快捷键或托盘呼出</span>
          <span v-if="startupError" class="setting-desc" role="status">{{ startupError }}</span>
        </label>
        <div class="setting-control">
          <input id="startup-at-login" v-model="startupEnabled" type="checkbox"
            :disabled="startupEnabled === null || startupBusy" @change="saveStartup" />
          <button v-if="startupEnabled === null && startupError" class="control-btn" type="button"
            @click="loadStartup">重试</button>
        </div>
      </div>
      <div class="setting-item">
        <div class="setting-label">
          <span>呼出快捷键</span>
          <span class="setting-desc">设置全局快捷键来呼出应用</span>
        </div>
        <div class="setting-control">
          <HotkeyInput :model-value="hotkey" :disabled="hotkeySaving" @change="applyHotkey" />
          <div ref="quickActionsRef" class="quick-actions-wrapper">
            <button
              type="button"
              class="icon-btn quick-actions-trigger"
              :class="{ active: showHotkeyQuickActions }"
              title="快捷设置"
              aria-label="快捷键预设"
              :aria-expanded="showHotkeyQuickActions"
              @click.stop="showHotkeyQuickActions = !showHotkeyQuickActions"
            >
              <svg width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
                <circle cx="12" cy="12" r="3" />
                <path d="M19.4 15a1.65 1.65 0 0 0 .33 1.82l.06.06a2 2 0 1 1-2.83 2.83l-.06-.06a1.65 1.65 0 0 0-1.82-.33 1.65 1.65 0 0 0-1 1.51V21a2 2 0 1 1-4 0v-.09A1.65 1.65 0 0 0 9 19.4a1.65 1.65 0 0 0-1.82.33l-.06.06a2 2 0 1 1-2.83-2.83l.06-.06a1.65 1.65 0 0 0 .33-1.82 1.65 1.65 0 0 0-1.51-1H3a2 2 0 1 1 0-4h.09A1.65 1.65 0 0 0 4.6 9a1.65 1.65 0 0 0-.33-1.82l-.06-.06a2 2 0 1 1 2.83-2.83l.06.06a1.65 1.65 0 0 0 1.82.33H9a1.65 1.65 0 0 0 1-1.51V3a2 2 0 1 1 4 0v.09a1.65 1.65 0 0 0 1 1.51 1.65 1.65 0 0 0 1.82-.33l.06-.06a2 2 0 1 1 2.83 2.83l-.06.06a1.65 1.65 0 0 0-.33 1.82V9a1.65 1.65 0 0 0 1.51 1H21a2 2 0 1 1 0 4h-.09a1.65 1.65 0 0 0-1.51 1z" />
              </svg>
            </button>
            <Transition name="dropdown">
              <div v-if="showHotkeyQuickActions" class="quick-actions-dropdown" @click.stop>
                <button
                  v-for="preset in hotkeyPresets"
                  :key="preset.value"
                  type="button"
                  class="quick-actions-item"
                  :class="{ active: hotkey === preset.value }"
                  @click="selectHotkeyPreset(preset.value)"
                >
                  <div class="quick-actions-item-info">
                    <span class="quick-actions-item-label">{{ preset.label }}</span>
                    <span class="quick-actions-item-desc">快速应用该快捷键预设</span>
                  </div>
                </button>
                <button
                  type="button"
                  class="quick-actions-item quick-actions-item-reset"
                  @click="selectHotkeyPreset('')"
                >
                  <div class="quick-actions-item-info">
                    <span class="quick-actions-item-label">重置</span>
                    <span class="quick-actions-item-desc">恢复为默认快捷键 {{ defaultHotkey }}</span>
                  </div>
                </button>
              </div>
            </Transition>
          </div>
        </div>
      </div>
    </div>
    <div class="setting-group">
      <h3 class="setting-group-title">本地工具</h3>
      <div class="setting-item">
        <div class="setting-label"><span>本地命令</span></div>
        <div class="setting-control">
          <button class="control-btn" type="button" @click="emit('reload')">刷新索引</button>
          <button class="control-btn" type="button" @click="emit('localCommands')">管理本地命令</button>
        </div>
      </div>
      <form class="setting-item" @submit.prevent="saveRetentionDays">
        <label class="setting-label" for="clipboard-retention-days">
          <span>剪贴板历史保留天数</span>
          <span class="setting-desc">超过保留天数的记录会自动清理</span>
          <span v-if="retentionError" class="setting-desc" role="status">{{ retentionError }}</span>
        </label>
        <div class="setting-control">
          <input id="clipboard-retention-days" v-model.number="retentionDays" class="history-retention"
            type="number" min="1" max="3650" step="1" required :disabled="savedRetentionDays === null || retentionSaving" />
          <button class="control-btn" type="submit"
            :disabled="retentionSaving || savedRetentionDays === null || retentionDays === savedRetentionDays">保存</button>
        </div>
      </form>
    </div>
    <AppearanceSettings :settings="settings.appearance" />
    <div class="setting-group">
      <h3 class="setting-group-title">终端打开</h3>
      <div class="setting-item">
        <div class="setting-label">
          <span>打开终端应用</span>
          <span class="setting-desc">选择在终端中打开目录时使用的终端程序</span>
        </div>
        <div class="setting-control">
          <SettingDropdown v-model="general.terminalType" :options="terminalOptions" aria-label="打开终端应用"
            :disabled="generalSaving" @change="saveGeneralSettings({ terminalType: $event })" />
        </div>
      </div>
      <div v-if="general.terminalType === 'custom'" class="setting-item">
        <div class="setting-label">
          <span>自定义命令</span>
          <span class="setting-desc">输入终端可执行路径或启动命令</span>
        </div>
        <div class="setting-control">
          <input v-model="general.terminalCustomCommand" class="text-setting-input" type="text"
            placeholder="例如：wt.exe -d" :disabled="generalSaving"
            @change="saveGeneralSettings({ terminalCustomCommand: general.terminalCustomCommand })" />
        </div>
      </div>
    </div>
    <SearchSettings :appearance-settings="settings.appearance" :general-settings="settings.general" />
    <BehaviorSettings :settings="settings.general" />
    <div class="setting-group">
      <h3 class="setting-group-title">应用信息</h3>
      <div class="setting-item">
        <div class="setting-label">
          <span>软件更新</span>
          <span v-if="updateVersion" class="setting-desc" role="status">
            {{ installingUpdate ? updateStatus : `可更新至 v${updateVersion}` }}
          </span>
        </div>
        <div class="setting-control">
          <button v-if="updateVersion" class="control-btn primary" type="button" :disabled="checkingUpdate || installingUpdate" @click="installUpdate">
            立即更新
          </button>
          <button v-if="updateVersion" class="control-btn" type="button" :disabled="installingUpdate" @click="openUpdatePage">查看下载</button>
          <button class="control-btn" type="button" :disabled="checkingUpdate || installingUpdate" @click="checkUpdate(true)">
            {{ checkingUpdate ? "正在检查…" : "检查更新" }}
          </button>
        </div>
      </div>
      <div class="setting-item">
        <div class="setting-label"><span>开源许可证</span></div>
        <button class="control-btn" type="button" @click="emit('showLicense')">查看</button>
      </div>
      <div class="setting-item">
        <div class="setting-label"><span>退出 WTools</span></div>
        <button class="control-btn" type="button" @click="emit('quit')">退出</button>
      </div>
    </div>
    <LauncherWakeSettings @notice="report" />
    <SuperPanelSettings @notice="report" />
    <div class="setting-group">
      <h3 class="setting-group-title">网络</h3>
      <div class="setting-item">
        <div class="setting-label">
          <span>网络代理</span>
          <span class="setting-desc">为插件市场下载与云同步请求启用 HTTP/HTTPS 代理</span>
        </div>
        <div class="setting-control">
          <input v-model="general.proxyEnabled" type="checkbox" aria-label="网络代理"
            :disabled="generalSaving" @change="saveGeneralSettings({ proxyEnabled: general.proxyEnabled })" />
        </div>
      </div>
      <div v-if="general.proxyEnabled" class="setting-item">
        <div class="setting-label">
          <span>代理地址</span>
          <span class="setting-desc">例如 http://127.0.0.1:7890</span>
        </div>
        <div class="setting-control">
          <input v-model="general.proxyUrl" class="text-setting-input" type="url"
            placeholder="http://127.0.0.1:7890" :disabled="generalSaving"
            @change="saveGeneralSettings({ proxyUrl: general.proxyUrl })" />
        </div>
      </div>
    </div>
    <div class="setting-group">
      <h3 class="setting-group-title">开发者</h3>
      <div class="setting-item">
        <div class="setting-label">
          <span>开发者工具位置</span>
          <span class="setting-desc">打开 WebView 调试工具时的停靠方式</span>
        </div>
        <div class="setting-control">
          <SettingDropdown v-model="general.devtoolsMode" :options="devToolsModeOptions" aria-label="开发者工具位置"
            :disabled="generalSaving" @change="saveGeneralSettings({ devtoolsMode: $event })" />
        </div>
      </div>
      <div class="setting-item">
        <div class="setting-label">
          <span>关闭 GPU 加速</span>
          <span class="setting-desc">禁用 WebView2 硬件渲染（重启后生效，可解决部分显卡渲染异常）</span>
        </div>
        <div class="setting-control">
          <input v-model="general.disableGpu" type="checkbox" aria-label="关闭 GPU 加速"
            :disabled="generalSaving" @change="saveGeneralSettings({ disableGpu: general.disableGpu })" />
        </div>
      </div>
    </div>
  </section>
</template>

<style scoped>
.general-settings {
  padding: 20px;
  background: var(--bg-color);
}
.general-settings :deep(.setting-group) {
  margin-bottom: 28px;
}
.general-settings :deep(.setting-group:last-child) { margin-bottom: 0; }
.general-settings :deep(.setting-group-title) {
  margin: 0 0 4px 0;
  color: var(--primary-color);
  font-size: 14px;
  font-weight: 600;
  line-height: 1.4;
}
.general-settings :deep(.setting-item) {
  padding: 20px 0;
  gap: 16px;
}
.general-settings :deep(.setting-label) { min-width: 0; gap: 5px; overflow-wrap: anywhere; }
.general-settings :deep(.setting-control) { flex: 0 0 auto; gap: 10px; }
.quick-actions-wrapper {
  position: relative;
}
.quick-actions-trigger {
  color: var(--text-secondary);
}
.quick-actions-trigger:hover,
.quick-actions-trigger.active {
  background: var(--hover-bg);
  color: var(--primary-color);
}
.quick-actions-dropdown {
  position: absolute;
  top: calc(100% + 8px);
  right: 0;
  width: 240px;
  background: var(--card-bg);
  border: 1px solid var(--divider-color);
  border-radius: 10px;
  box-shadow: 0 8px 24px rgba(0, 0, 0, 0.14);
  z-index: 100;
  overflow: hidden;
}
.quick-actions-item {
  width: 100%;
  display: flex;
  align-items: center;
  padding: 10px 14px;
  text-align: left;
  transition: background 0.15s ease;
}
.quick-actions-item + .quick-actions-item {
  border-top: 1px solid var(--divider-color);
}
.quick-actions-item:hover {
  background: var(--hover-bg);
}
.quick-actions-item.active {
  background: var(--active-bg);
}
.quick-actions-item-info {
  display: flex;
  flex-direction: column;
  gap: 2px;
}
.quick-actions-item-label {
  font-size: 13px;
  font-weight: 500;
  color: var(--text-color);
}
.quick-actions-item-desc {
  font-size: 11px;
  color: var(--text-secondary);
}
.dropdown-enter-active,
.dropdown-leave-active {
  transition: opacity 0.15s ease, transform 0.15s ease;
}
.dropdown-enter-from,
.dropdown-leave-to {
  opacity: 0;
  transform: translateY(-4px) scale(0.98);
}
.general-settings :deep(.text-setting-input) {
  width: 190px;
  min-height: 32px;
  padding: 5px 10px;
  border: 1.5px solid var(--control-border);
  border-radius: 6px;
  background: var(--control-bg);
  color: var(--text-color);
  font-size: 13px;
  transition: all 0.2s ease;
}
.general-settings :deep(.text-setting-input:focus) {
  outline: none;
  border-color: color-mix(in srgb, var(--primary-color), black 15%);
  background: var(--active-bg);
}
.general-settings :deep(.setting-control input[type="checkbox"]) {
  appearance: none;
  position: relative;
  display: inline-block;
  width: 44px;
  height: 24px;
  margin: 0;
  border: 2px solid var(--control-border);
  border-radius: 24px;
  background: var(--control-bg);
  cursor: pointer;
  transition: all 0.25s ease;
}
.general-settings :deep(.setting-control input[type="checkbox"]::before) {
  content: "";
  position: absolute;
  left: 2px;
  top: 2px;
  width: 16px;
  height: 16px;
  border-radius: 50%;
  background: var(--text-color);
  box-shadow: 0 2px 4px rgba(0, 0, 0, 0.2);
  transition: all 0.25s ease;
}
.general-settings :deep(.setting-control input[type="checkbox"]:not(:disabled):hover) {
  background: var(--hover-bg);
}
.general-settings :deep(.setting-control input[type="checkbox"]:not(:disabled):hover::before) {
  transform: scale(1.12);
}
.general-settings :deep(.setting-control input[type="checkbox"]:checked) {
  border-color: color-mix(in srgb, var(--primary-color), black 15%);
  background: color-mix(in srgb, var(--primary-color), black 15%);
}
.general-settings :deep(.setting-control input[type="checkbox"]:checked::before) {
  transform: translateX(20px);
  background: #ffffff;
}
.general-settings :deep(.setting-control input[type="checkbox"]:checked:not(:disabled):hover::before) {
  transform: translateX(20px) scale(1.12);
}
.general-settings :deep(.setting-control input[type="checkbox"]:disabled) { opacity: .5; cursor: default; }
@media (max-width: 635px) {
  .general-settings :deep(.setting-item) { flex-wrap: wrap; }
  .general-settings :deep(.setting-control) { flex-wrap: wrap; max-width: 100%; }
}
@media (forced-colors: active) {
  .general-settings :deep(.setting-control input[type="checkbox"]) { appearance: auto; display: initial; }
  .general-settings :deep(.setting-control input[type="checkbox"]::before) { display: none; }
}
</style>
