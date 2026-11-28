<script setup>
import SettingDropdown from "../common/SettingDropdown.vue";
import SettingSlider from "../common/SettingSlider.vue";

const props = defineProps({ settings: { type: Object, required: true } });
const {
  appearance, appearanceReady, appearanceSaving, compactHeader, material, primaryColor, customColor,
  windowOpacity, lightBgOpacity, darkBgOpacity, hasWallpaper, wallpaperDataUrl, wallpaperOpacity,
  wallpaperBlur, appearanceConfigBusy, saveAppearanceConfig, pickWallpaper, clearWallpaper,
  saveSyncAppearance,
} = props.settings;

const themeOptions = [
  { value: "system", label: "跟随系统" },
  { value: "light", label: "明亮" },
  { value: "dark", label: "暗黑" },
];

const materialOptions = [
  { value: "mica", label: "Mica（云母）" },
  { value: "acrylic", label: "Acrylic（亚克力）" },
  { value: "none", label: "无" },
];

const themeColors = [
  { value: "green", label: "翡翠绿", hex: "#059669" },
  { value: "blue", label: "天空蓝", hex: "#0284c7" },
  { value: "purple", label: "优雅紫", hex: "#7c3aed" },
  { value: "orange", label: "活力橙", hex: "#ea580c" },
  { value: "red", label: "中国红", hex: "#dc2626" },
  { value: "pink", label: "樱花粉", hex: "#db2777" },
];
</script>

<template>
  <div class="setting-group">
    <h3 class="setting-group-title">外观</h3>
    <div class="setting-item">
      <div class="setting-label">
        <span>主题设置</span>
        <span class="setting-desc">切换浅色、深色或跟随系统外观</span>
      </div>
      <div class="setting-control">
        <SettingDropdown v-model="appearance" :options="themeOptions" aria-label="主题设置"
          :disabled="!appearanceReady || appearanceSaving"
          @change="saveSyncAppearance({ theme: appearance })" />
      </div>
    </div>
    <div class="setting-item">
      <div class="setting-label">
        <span>主题色</span>
        <span class="setting-desc">自定义应用的主色调</span>
      </div>
      <div class="setting-control color-control">
        <button v-for="color in themeColors" :key="color.value" type="button" class="color-option"
          :class="{ active: primaryColor === color.value }" :style="{ backgroundColor: color.hex }"
          :title="color.label" :aria-label="color.label" :aria-pressed="primaryColor === color.value"
          @click="primaryColor = color.value; saveAppearanceConfig({ primaryColor: color.value })"></button>
        <label class="color-option custom-color-option" :class="{ active: primaryColor === 'custom' }"
          :style="{ backgroundColor: customColor }" title="自定义颜色">
          <input v-model="customColor" type="color" class="color-picker-hidden" aria-label="自定义主题色"
            @input="primaryColor = 'custom'"
            @change="primaryColor = 'custom'; saveAppearanceConfig({ primaryColor: 'custom', customColor })" />
        </label>
      </div>
    </div>
    <div class="setting-item">
      <div class="setting-label">
        <span>窗口材质</span>
        <span class="setting-desc">选择窗口背景材质效果（需要 Windows 11）</span>
      </div>
      <div class="setting-control">
        <SettingDropdown v-model="material" :options="materialOptions" aria-label="窗口材质" />
      </div>
    </div>
    <div class="setting-item">
      <div class="setting-label">
        <span>窗口不透明度</span>
        <span class="setting-desc">调整主搜索窗口的整体透明度</span>
      </div>
      <div class="setting-control">
        <SettingSlider
          v-model="windowOpacity"
          :min="0.3"
          :max="1"
          :step="0.01"
          aria-label="窗口不透明度"
          :disabled="appearanceConfigBusy"
          :formatter="(value) => `${Math.round(value * 100)}%`"
          @change="saveAppearanceConfig({ windowOpacity: $event })"
        />
      </div>
    </div>
    <div class="setting-item">
      <div class="setting-label">
        <span>明亮模式背景色透明度</span>
        <span class="setting-desc">调整明亮模式下窗口背景的透明度</span>
      </div>
      <div class="setting-control">
        <SettingSlider
          v-model="lightBgOpacity"
          :min="0"
          :max="1"
          :step="0.01"
          aria-label="明亮模式背景色透明度"
          :disabled="appearanceConfigBusy"
          :formatter="(value) => `${Math.round(value * 100)}%`"
          @change="saveAppearanceConfig({ lightBgOpacity: $event })"
        />
      </div>
    </div>
    <div class="setting-item">
      <div class="setting-label">
        <span>暗黑模式背景色透明度</span>
        <span class="setting-desc">调整暗黑模式下窗口背景的透明度</span>
      </div>
      <div class="setting-control">
        <SettingSlider
          v-model="darkBgOpacity"
          :min="0"
          :max="1"
          :step="0.01"
          aria-label="暗黑模式背景色透明度"
          :disabled="appearanceConfigBusy"
          :formatter="(value) => `${Math.round(value * 100)}%`"
          @change="saveAppearanceConfig({ darkBgOpacity: $event })"
        />
      </div>
    </div>
    <div class="setting-item wallpaper-setting-item">
      <div class="setting-label">
        <span>主搜索窗口壁纸</span>
        <span class="setting-desc">仅在主搜索窗口显示自定义背景图片</span>
      </div>
      <div class="setting-control wallpaper-control">
        <div v-if="hasWallpaper && wallpaperDataUrl" class="wallpaper-preview-wrapper">
          <img :src="wallpaperDataUrl" class="wallpaper-preview" alt="壁纸预览" />
        </div>
        <button class="control-btn" type="button" :disabled="appearanceConfigBusy" @click="pickWallpaper">
          {{ hasWallpaper ? "更换壁纸" : "选择壁纸" }}
        </button>
        <button v-if="hasWallpaper" class="control-btn danger" type="button"
          :disabled="appearanceConfigBusy" @click="clearWallpaper">清除</button>
      </div>
    </div>
    <div v-if="hasWallpaper" class="setting-item">
      <div class="setting-label">
        <span>壁纸透明度</span>
        <span class="setting-desc">调节搜索窗口壁纸的显示浓度</span>
      </div>
      <div class="setting-control">
        <SettingSlider
          v-model="wallpaperOpacity"
          :min="0"
          :max="1"
          :step="0.01"
          aria-label="壁纸透明度"
          :disabled="appearanceConfigBusy"
          :formatter="(value) => `${Math.round(value * 100)}%`"
          @change="saveAppearanceConfig({ wallpaperOpacity: $event })"
        />
      </div>
    </div>
    <div v-if="hasWallpaper" class="setting-item">
      <div class="setting-label">
        <span>壁纸模糊</span>
        <span class="setting-desc">为搜索窗口壁纸添加高斯模糊</span>
      </div>
      <div class="setting-control">
        <SettingSlider
          v-model="wallpaperBlur"
          :min="0"
          :max="40"
          :step="1"
          aria-label="壁纸模糊"
          :disabled="appearanceConfigBusy"
          :formatter="(value) => `${Math.round(value)}px`"
          @change="saveAppearanceConfig({ wallpaperBlur: $event })"
        />
      </div>
    </div>
    <div class="setting-item">
      <div class="setting-label">
        <span>紧凑顶部栏</span>
        <span class="setting-desc">缩小搜索框与设置页顶栏高度</span>
      </div>
      <div class="setting-control">
        <input v-model="compactHeader" type="checkbox" aria-label="紧凑顶部栏"
          :disabled="!appearanceReady || appearanceSaving" @change="saveSyncAppearance({ compactHeader })">
      </div>
    </div>
  </div>
</template>

<style scoped>
.color-control {
  gap: 8px;
}
.color-option {
  width: 24px;
  height: 24px;
  border-radius: 50%;
  border: 2px solid transparent;
  cursor: pointer;
  transition: transform 0.15s ease, box-shadow 0.15s ease;
}
.color-option:hover {
  transform: scale(1.1);
}
.color-option.active {
  box-shadow: 0 0 0 2px var(--bg-color), 0 0 0 4px var(--primary-color);
}
.custom-color-option {
  position: relative;
  display: inline-block;
  background-image: conic-gradient(#ef4444, #f59e0b, #10b981, #3b82f6, #8b5cf6, #ec4899, #ef4444);
}
.color-picker-hidden {
  position: absolute;
  inset: 0;
  width: 100%;
  height: 100%;
  opacity: 0;
  cursor: pointer;
}
.wallpaper-control {
  gap: 10px;
}
.wallpaper-preview-wrapper {
  width: 72px;
  height: 44px;
  overflow: hidden;
  border: 1px solid var(--control-border);
  border-radius: 6px;
  background: var(--control-bg);
}
.wallpaper-preview {
  width: 100%;
  height: 100%;
  object-fit: cover;
  display: block;
}
</style>
