<script setup>
import { computed } from "vue";
import SettingDropdown from "../common/SettingDropdown.vue";

const props = defineProps({ appearanceSettings: { type: Object, required: true }, generalSettings: { type: Object, required: true } });
const {
  rowChoices, recentRows, pinnedRows, appearanceReady, appearanceSaving, listMode, hasAvatar, avatarDataUrl, appearanceConfigBusy,
  pickAvatar, clearAvatar, saveSyncAppearance,
} = props.appearanceSettings;
const { searchPlaceholder, showRecentInSearch, showMatchRecommendation, general, generalSaving, saveGeneralSettings } = props.generalSettings;
const rowOptions = computed(() => rowChoices.map((count) => ({ value: count, label: `${count} 行` })));

const tabKeyFunctionOptions = [
  { value: "navigate", label: "切换选中" },
  { value: "target-command", label: "目标指令" },
];

const listModeOptions = [
  { value: false, label: "聚合模式" },
  { value: true, label: "列表模式" },
];
</script>

<template>
  <div class="setting-group">
    <h3 class="setting-group-title">搜索</h3>
    <div class="setting-item">
      <div class="setting-label">
        <span>搜索框提示文字</span>
        <span class="setting-desc">自定义搜索框的占位提示文本</span>
      </div>
      <div class="setting-control">
        <input v-model="searchPlaceholder" class="text-setting-input" type="text" maxlength="40"
          placeholder="搜索应用或输入命令" aria-label="搜索框提示文字"
          @change="saveGeneralSettings({ searchPlaceholder })" />
        <button class="control-btn" type="button" :disabled="searchPlaceholder === '搜索应用或输入命令'"
          @click="searchPlaceholder = '搜索应用或输入命令'; saveGeneralSettings({ searchPlaceholder: '搜索应用或输入命令' })">重置</button>
      </div>
    </div>
    <div class="setting-item">
      <div class="setting-label">
        <span>搜索框头像</span>
        <span class="setting-desc">自定义主搜索框右侧显示的图标或头像</span>
      </div>
      <div class="setting-control">
        <img v-if="hasAvatar && avatarDataUrl" :src="avatarDataUrl" class="avatar-preview" alt="头像预览" />
        <button class="control-btn" type="button" :disabled="appearanceConfigBusy" @click="pickAvatar">
          {{ hasAvatar ? "更换头像" : "选择头像" }}
        </button>
        <button v-if="hasAvatar" class="control-btn danger" type="button"
          :disabled="appearanceConfigBusy" @click="clearAvatar">恢复默认</button>
      </div>
    </div>
    <div class="setting-item">
      <div class="setting-label">
        <span>搜索框显示最近使用</span>
        <span class="setting-desc">未输入搜索词时展示最近使用的命令</span>
      </div>
      <div class="setting-control">
        <input v-model="showRecentInSearch" type="checkbox" aria-label="搜索框显示最近使用"
          @change="saveGeneralSettings({ showRecentInSearch })" />
      </div>
    </div>
    <div class="setting-item">
      <div class="setting-label">
        <span>匹配推荐</span>
        <span class="setting-desc">根据剪贴板内容或前台窗口推荐可用指令</span>
      </div>
      <div class="setting-control">
        <input v-model="showMatchRecommendation" type="checkbox" aria-label="匹配推荐"
          @change="saveGeneralSettings({ showMatchRecommendation })" />
      </div>
    </div>
    <div class="setting-item">
      <div class="setting-label">
        <span>本地应用搜索</span>
        <span class="setting-desc">开启后搜索结果包含本地安装的桌面应用</span>
      </div>
      <div class="setting-control">
        <input v-model="general.localAppSearch" type="checkbox" aria-label="本地应用搜索"
          :disabled="generalSaving" @change="saveGeneralSettings({ localAppSearch: general.localAppSearch })" />
      </div>
    </div>
    <div class="setting-item">
      <div class="setting-label">
        <span>空格打开指令</span>
        <span class="setting-desc">搜索框为空且选中条目时，按空格键直接打开</span>
      </div>
      <div class="setting-control">
        <input v-model="general.spaceOpenCommand" type="checkbox" aria-label="空格打开指令"
          :disabled="generalSaving" @change="saveGeneralSettings({ spaceOpenCommand: general.spaceOpenCommand })" />
      </div>
    </div>
    <div class="setting-item">
      <div class="setting-label">
        <span>Tab 功能</span>
        <span class="setting-desc">设置搜索框内按 Tab 键的行为</span>
      </div>
      <div class="setting-control">
        <SettingDropdown v-model="general.tabKeyFunction" :options="tabKeyFunctionOptions" aria-label="Tab 功能"
          :disabled="generalSaving" @change="saveGeneralSettings({ tabKeyFunction: $event })" />
      </div>
    </div>
    <div v-if="general.tabKeyFunction === 'target-command'" class="setting-item">
      <div class="setting-label">
        <span>Tab 键目标指令</span>
        <span class="setting-desc">按下 Tab 键时自动填入的目标指令关键词</span>
      </div>
      <div class="setting-control">
        <input v-model="general.tabTargetCommand" class="text-setting-input" type="text"
          placeholder="例如：剪贴板" :disabled="generalSaving"
          @change="saveGeneralSettings({ tabTargetCommand: general.tabTargetCommand })" />
      </div>
    </div>
    <div class="setting-item">
      <div class="setting-label"><span>搜索结果显示模式</span></div>
      <div class="setting-control">
        <SettingDropdown v-model="listMode" :options="listModeOptions" aria-label="搜索结果显示模式"
          :disabled="!appearanceReady || appearanceSaving"
          @change="saveSyncAppearance({ listMode })" />
      </div>
    </div>
    <div class="setting-item">
      <label class="setting-label" for="recent-rows"><span>最近使用显示行数</span></label>
      <div class="setting-control">
        <SettingDropdown id="recent-rows" v-model="recentRows" :options="rowOptions" :disabled="listMode" />
      </div>
    </div>
    <div class="setting-item">
      <label class="setting-label" for="pinned-rows"><span>固定栏显示行数</span></label>
      <div class="setting-control">
        <SettingDropdown id="pinned-rows" v-model="pinnedRows" :options="rowOptions" :disabled="listMode" />
      </div>
    </div>
  </div>
</template>

<style scoped>
.avatar-preview {
  width: 34px;
  height: 34px;
  border-radius: 50%;
  object-fit: cover;
  border: 1px solid var(--control-border);
}
</style>
