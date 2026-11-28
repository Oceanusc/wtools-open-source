<script setup>
import { onMounted, ref } from "vue";
import { settingsHost } from "../../host/settings";
import SettingDropdown from "./common/SettingDropdown.vue";

const emit = defineEmits(["notice"]);
const positionOptions = [
  { value: "primary", label: "主屏居中" },
  { value: "cursor", label: "鼠标屏居中" },
  { value: "lastActive", label: "上次活动屏居中" },
  { value: "remember", label: "记住上次位置" },
];
const position = ref("");
const blockedApps = ref("");
const blockedAppList = ref([]);
const floatingBall = ref(false);
const floatingBallText = ref("W");
const floatingBallDoubleClickCommand = ref("");
const showTrayIcon = ref(true);
const ignoreFullscreenHotkeys = ref(false);
const saving = ref(false);
let saved;

function apply(config) {
  saved = config;
  position.value = config.position;
  blockedAppList.value = config.blockedApps ?? [];
  blockedApps.value = blockedAppList.value.join("\n");
  floatingBall.value = config.floatingBall;
  floatingBallText.value = config.floatingBallText || "W";
  floatingBallDoubleClickCommand.value = config.floatingBallDoubleClickCommand || "";
  showTrayIcon.value = config.showTrayIcon !== false;
  ignoreFullscreenHotkeys.value = Boolean(config.ignoreFullscreenHotkeys);
}

async function save(change) {
  if (!saved || saving.value) return;
  saving.value = true;
  try {
    saved = await settingsHost.wake({ ...saved, ...change });
    apply(saved);
  } catch (error) {
    apply(saved);
    emit("notice", error, true);
  } finally {
    saving.value = false;
  }
}

function saveBlockedApps() {
  const names = blockedApps.value.split(/\r?\n/).map((name) => name.trim()).filter(Boolean);
  return save({ blockedApps: [...new Set(names)] });
}

async function blockLastWindow() {
  if (saving.value) return;
  saving.value = true;
  try {
    saved = await settingsHost.blockLastWindow();
    apply(saved);
    emit("notice", "已添加到唤醒黑名单");
  } catch (error) {
    emit("notice", error, true);
  } finally {
    saving.value = false;
  }
}

function removeBlockedApp(index) {
  const next = blockedAppList.value.filter((_, i) => i !== index);
  return save({ blockedApps: next });
}

onMounted(async () => {
  try {
    apply(await settingsHost.wake());
  } catch (error) {
    emit("notice", error, true);
  }
});
</script>

<template>
  <section v-if="position" class="setting-group">
    <h3 class="setting-group-title">唤醒与托盘</h3>
    <div class="setting-item">
      <label class="setting-label" for="launcher-tray-icon">
        <span>显示托盘图标</span>
        <span class="setting-desc">在系统托盘中显示应用图标</span>
      </label>
      <div class="setting-control">
        <input id="launcher-tray-icon" v-model="showTrayIcon" type="checkbox"
          :disabled="saving" @change="save({ showTrayIcon })" />
      </div>
    </div>
    <div class="setting-item">
      <label class="setting-label" for="launcher-ignore-fullscreen">
        <span>全屏模式下忽略热键</span>
        <span class="setting-desc">当前台全屏应用激活时禁用快捷键（建议游戏时打开）</span>
      </label>
      <div class="setting-control">
        <input id="launcher-ignore-fullscreen" v-model="ignoreFullscreenHotkeys" type="checkbox"
          :disabled="saving" @change="save({ ignoreFullscreenHotkeys })" />
      </div>
    </div>
    <div class="setting-item">
      <label class="setting-label" for="launcher-floating-ball">
        <span>显示桌面悬浮球</span>
        <span class="setting-desc">单击呼出搜索框，按住可拖动</span>
      </label>
      <div class="setting-control">
        <input id="launcher-floating-ball" v-model="floatingBall" type="checkbox"
          :disabled="saving" @change="save({ floatingBall })" />
      </div>
    </div>
    <div v-if="floatingBall" class="setting-item">
      <label class="setting-label" for="floating-ball-text">
        <span>悬浮球文字</span>
        <span class="setting-desc">自定义悬浮球显示的文字（最多 4 个字符）</span>
      </label>
      <div class="setting-control">
        <input id="floating-ball-text" v-model="floatingBallText" class="wake-text-input" type="text" maxlength="4"
          :disabled="saving" @change="save({ floatingBallText })" />
      </div>
    </div>
    <div v-if="floatingBall" class="setting-item">
      <label class="setting-label" for="floating-ball-dblclick">
        <span>悬浮球双击目标指令</span>
        <span class="setting-desc">双击悬浮球时自动填入或执行的指令关键词</span>
      </label>
      <div class="setting-control">
        <input id="floating-ball-dblclick" v-model="floatingBallDoubleClickCommand" class="wake-text-input" type="text"
          placeholder="例如：剪贴板" :disabled="saving" @change="save({ floatingBallDoubleClickCommand })" />
      </div>
    </div>
    <div class="setting-item">
      <label class="setting-label" for="launcher-wake-position">
        <span>窗口呼出位置</span>
        <span class="setting-desc">设置主窗口每次呼出时显示的屏幕位置</span>
      </label>
      <div class="setting-control">
        <SettingDropdown id="launcher-wake-position" v-model="position" :options="positionOptions"
          aria-label="窗口呼出位置" :disabled="saving" @change="save({ position })" />
      </div>
    </div>
    <div class="setting-item blocked-apps-setting">
      <div class="blocked-apps-content">
        <div class="blocked-apps-header">
          <label class="setting-label" for="launcher-wake-blocked-apps">
            <span>唤醒黑名单</span>
            <span class="setting-desc">名单内应用处于前台时，呼出快捷键暂停。可快捷添加上一个前台窗口或每行填写 .exe 文件名</span>
          </label>
          <div class="setting-control">
            <button class="control-btn" type="button" :disabled="saving" @click="blockLastWindow">添加上一个窗口</button>
          </div>
        </div>
        <div v-if="blockedAppList.length" class="blocked-apps-tags">
          <span v-for="(app, index) in blockedAppList" :key="app" class="blocked-app-tag">
            {{ app }}
            <button class="blocked-app-remove" type="button" :aria-label="`移除 ${app}`" :disabled="saving"
              @click="removeBlockedApp(index)">&times;</button>
          </span>
        </div>
        <div class="blocked-apps-manual">
          <textarea id="launcher-wake-blocked-apps" v-model="blockedApps" class="blocked-apps" rows="2"
            placeholder="例如：game.exe" :disabled="saving" spellcheck="false"></textarea>
          <button class="control-btn" type="button" :disabled="saving" @click="saveBlockedApps">保存名单</button>
        </div>
      </div>
    </div>
  </section>
</template>

<style scoped>
.blocked-apps-setting {
  display: block;
}
.blocked-apps-content {
  display: flex;
  flex-direction: column;
  gap: 10px;
}
.blocked-apps-header {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 16px;
}
.blocked-apps-tags {
  display: flex;
  flex-wrap: wrap;
  gap: 6px;
}
.blocked-app-tag {
  display: inline-flex;
  align-items: center;
  gap: 6px;
  padding: 4px 10px;
  border-radius: 14px;
  background: var(--control-bg);
  border: 1px solid var(--control-border);
  font-size: 12px;
  color: var(--text-color);
}
.blocked-app-remove {
  display: inline-flex;
  align-items: center;
  justify-content: center;
  width: 16px;
  height: 16px;
  border-radius: 50%;
  color: var(--text-secondary);
  font-size: 14px;
  line-height: 1;
}
.blocked-app-remove:hover {
  background: var(--hover-bg);
  color: var(--danger-color);
}
.blocked-apps-manual {
  display: flex;
  align-items: flex-end;
  gap: 10px;
}
.blocked-apps {
  width: min(240px, 100%);
  padding: 6px 10px;
  resize: vertical;
  color: var(--text-color);
  background: var(--control-bg);
  border: 1.5px solid var(--control-border);
  border-radius: 6px;
  font-size: 13px;
  transition: all 0.2s ease;
}
.blocked-apps:focus,
.wake-text-input:focus {
  outline: none;
  border-color: color-mix(in srgb, var(--primary-color), black 15%);
  background: var(--active-bg);
}
.wake-text-input {
  width: 170px;
  min-height: 32px;
  padding: 5px 10px;
  color: var(--text-color);
  background: var(--control-bg);
  border: 1.5px solid var(--control-border);
  border-radius: 6px;
  font-size: 13px;
  transition: all 0.2s ease;
}
</style>
