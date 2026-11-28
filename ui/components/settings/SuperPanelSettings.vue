<script setup>
import { computed, onMounted, ref } from "vue";
import { panelHost } from "../../host/panel";
import SettingDropdown from "./common/SettingDropdown.vue";

const emit = defineEmits(["notice"]);
const options = [
  { value: "middle", label: "鼠标中键" },
  { value: "right", label: "鼠标右键" },
  { value: "back", label: "鼠标后退键" },
  { value: "forward", label: "鼠标前进键" },
];
const triggerOptions = computed(() => [
  { value: "longPress", label: "长按" },
  { value: "press", label: "按下即触发", disabled: config.value?.mouseButton === "right" },
]);
const config = ref(null);
const saving = ref(false);
const blockedApps = ref("");
let saved;

async function save() {
  if (!config.value || saving.value) return;
  if (config.value.mouseButton === "right") config.value.trigger = "longPress";
  const next = { ...config.value };
  saving.value = true;
  try {
    await panelHost.save(next);
    saved = next;
  } catch (error) {
    config.value = { ...saved };
    emit("notice", error, true);
  } finally { saving.value = false; }
}

function preview() {
  panelHost.open().catch((error) => emit("notice", error, true));
}

function saveBlockedApps() {
  config.value.blockedApps = [...new Set(blockedApps.value.split(/\r?\n/)
    .map((name) => name.trim().toLowerCase()).filter(Boolean))];
  return save();
}

onMounted(() => panelHost.config().then((current) => {
  saved = current;
  config.value = { ...current };
  blockedApps.value = current.blockedApps.join("\n");
}).catch((error) => emit("notice", error, true)));
</script>

<!-- Layout adapted from ZTools GeneralSetting.vue (MIT), a4d0459. -->
<template>
  <section v-if="config" class="setting-group">
    <h3 class="setting-group-title">超级面板</h3>
    <div class="setting-item">
      <div class="setting-label">
        <span>启用超级面板</span>
        <span class="setting-desc">用鼠标按键弹出超级面板</span>
      </div>
      <div class="setting-control">
        <input v-model="config.enabled" type="checkbox" aria-label="启用超级面板" :disabled="saving" @change="save" />
      </div>
    </div>
    <div v-if="config.enabled" class="setting-item">
      <div class="setting-label"><span>触发按键</span></div>
      <div class="setting-control">
        <SettingDropdown v-model="config.mouseButton" :options="options" aria-label="触发按键"
          :disabled="saving" @change="save" />
      </div>
    </div>
    <div v-if="config.enabled" class="setting-item">
      <div class="setting-label"><span>触发方式</span></div>
      <div class="setting-control">
        <SettingDropdown v-model="config.trigger" :options="triggerOptions" aria-label="触发方式"
          :disabled="saving" @change="save" />
      </div>
    </div>
    <div v-if="config.enabled && config.trigger === 'longPress'" class="setting-item">
      <div class="setting-label"><span>长按时长（毫秒）</span></div>
      <div class="setting-control">
        <input v-model.number="config.longPressMs" class="history-retention" type="number" min="200" max="2000" step="50"
          aria-label="长按时长（毫秒）" :disabled="saving" @change="save" />
      </div>
    </div>
    <div v-if="config.enabled" class="setting-item">
      <div class="setting-label">
        <span>翻译</span>
        <span class="setting-desc">选中文本弹出超级面板时显示翻译选项</span>
      </div>
      <div class="setting-control">
        <input v-model="config.translateEnabled" type="checkbox" aria-label="翻译" :disabled="saving" @change="save" />
      </div>
    </div>
    <div v-if="config.enabled" class="setting-item">
      <label for="panel-blocked-apps" class="setting-label">
        <span>前台应用黑名单</span>
        <span class="setting-desc">每行填写一个 .exe 文件名，例如 notepad.exe</span>
      </label>
      <div class="setting-control">
        <textarea id="panel-blocked-apps" v-model="blockedApps" class="blocked-apps" rows="3"
          :disabled="saving" spellcheck="false"></textarea>
        <button class="control-btn" type="button" :disabled="saving" @click="saveBlockedApps">保存</button>
      </div>
    </div>
    <div class="setting-item">
      <div class="setting-label">
        <span>打开超级面板</span>
        <span class="setting-desc">从搜索结果的右键菜单添加固定项</span>
      </div>
      <button class="control-btn" type="button" @click="preview">打开</button>
    </div>
  </section>
</template>

<style scoped>
.blocked-apps {
  width: min(210px, 100%);
  padding: 6px 10px;
  resize: vertical;
  color: var(--text-color);
  background: var(--control-bg);
  border: 1.5px solid var(--control-border);
  border-radius: 6px;
  font-size: 13px;
  transition: all 0.2s ease;
}
.blocked-apps:focus {
  outline: none;
  border-color: color-mix(in srgb, var(--primary-color), black 15%);
  background: var(--active-bg);
}
</style>
