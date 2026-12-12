<script setup>
import SettingDropdown from "../common/SettingDropdown.vue";

const props = defineProps({ settings: { type: Object, required: true } });
const {
  autoClear, general, generalSaving, saveGeneralSettings,
} = props.settings;

const autoClearOptions = [
  { value: "immediately", label: "立即" },
  { value: "1m", label: "1分钟" },
  { value: "2m", label: "2分钟" },
  { value: "3m", label: "3分钟" },
  { value: "5m", label: "5分钟" },
  { value: "10m", label: "10分钟" },
  { value: "never", label: "从不" },
];

const autoPasteOptions = [
  { value: "off", label: "关闭" },
  { value: "1s", label: "1秒内" },
  { value: "3s", label: "3秒内" },
  { value: "5s", label: "5秒内" },
  { value: "10s", label: "10秒内" },
];

const autoBackToSearchOptions = [
  { value: "immediately", label: "立即" },
  { value: "30s", label: "30秒" },
  { value: "1m", label: "1分钟" },
  { value: "3m", label: "3分钟" },
  { value: "5m", label: "5分钟" },
  { value: "10m", label: "10分钟" },
  { value: "never", label: "从不" },
];
</script>

<template>
  <div class="setting-group">
    <h3 class="setting-group-title">行为</h3>
    <div class="setting-item">
      <div class="setting-label">
        <span>自动粘贴搜索框</span>
        <span class="setting-desc">复制内容后在指定时间内呼出时自动填入搜索框</span>
      </div>
      <div class="setting-control">
        <SettingDropdown v-model="general.autoPaste" :options="autoPasteOptions" aria-label="自动粘贴搜索框"
          :disabled="generalSaving" @change="saveGeneralSettings({ autoPaste: $event })" />
      </div>
    </div>
    <div class="setting-item">
      <div class="setting-label">
        <span>隐藏主窗口后节省模式</span>
        <span class="setting-desc">隐藏后释放搜索和图标缓存，并在支持的 WebView2 上降低主窗口内存占用目标</span>
      </div>
      <div class="setting-control">
        <input v-model="general.mainWindowSleep" type="checkbox" aria-label="隐藏主窗口后节省模式"
          :disabled="generalSaving" @change="saveGeneralSettings({ mainWindowSleep: general.mainWindowSleep })" />
      </div>
    </div>
    <div v-if="general.mainWindowSleep" class="setting-item">
      <div class="setting-label"><span>隐藏后等待时间</span></div>
      <div class="setting-control">
        <input v-model.number="general.mainWindowSleepSeconds" class="history-retention" type="number"
          min="10" max="3600" step="10" :disabled="generalSaving"
          @change="saveGeneralSettings({ mainWindowSleepSeconds: general.mainWindowSleepSeconds })" />
        <span class="setting-desc">秒</span>
      </div>
    </div>
    <div class="setting-item">
      <div class="setting-label">
        <span>自动清空搜索框</span>
        <span class="setting-desc">隐藏主窗口后自动清空搜索内容的时间</span>
      </div>
      <div class="setting-control">
        <SettingDropdown v-model="autoClear" :options="autoClearOptions" aria-label="自动清空搜索框"
          @change="saveGeneralSettings({ autoClear: $event })" />
      </div>
    </div>
    <div class="setting-item">
      <div class="setting-label">
        <span>插件内 ESC 直接隐藏</span>
        <span class="setting-desc">在二级页面按下 ESC 时直接隐藏主窗口而非返回搜索</span>
      </div>
      <div class="setting-control">
        <input v-model="general.hideMainWindowOnPluginEsc" type="checkbox" aria-label="插件内 ESC 直接隐藏"
          :disabled="generalSaving" @change="saveGeneralSettings({ hideMainWindowOnPluginEsc: general.hideMainWindowOnPluginEsc })" />
      </div>
    </div>
    <div class="setting-item">
      <div class="setting-label">
        <span>自动返回到搜索</span>
        <span class="setting-desc">离开搜索界面隐藏窗口后自动切回搜索首页</span>
      </div>
      <div class="setting-control">
        <SettingDropdown v-model="general.autoBackToSearch" :options="autoBackToSearchOptions" aria-label="自动返回到搜索"
          :disabled="generalSaving" @change="saveGeneralSettings({ autoBackToSearch: $event })" />
      </div>
    </div>
    <div class="setting-item">
      <div class="setting-label">
        <span>插件默认高度</span>
        <span class="setting-desc">打开独立插件窗口时的默认高度（像素）</span>
      </div>
      <div class="setting-control">
        <input v-model.number="general.pluginDefaultHeight" class="history-retention" type="number"
          min="300" max="1000" step="20" :disabled="generalSaving"
          @change="saveGeneralSettings({ pluginDefaultHeight: general.pluginDefaultHeight })" />
        <span class="setting-desc">px</span>
      </div>
    </div>
  </div>
</template>
