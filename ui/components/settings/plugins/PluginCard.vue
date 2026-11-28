<!-- Ported from ZTools (MIT), a4d0459. See licenses/ZTools-MIT.txt. -->
<script setup lang="ts">
import AdaptiveIcon from "../../AdaptiveIcon.vue"
type Plugin = { name: string; title: string; description: string; logo?: string; enabled: boolean }

defineProps<{ plugin: Plugin; busy: boolean }>()
defineEmits<{ click: []; open: [] }>()
</script>
<template>
  <div class="card plugin-card" :title="plugin.description" @click="$emit('click')">
    <div class="plugin-icon">
      <AdaptiveIcon
        v-if="plugin.logo"
        :src="plugin.logo"
        class="plugin-logo-img"
        alt="icon"
        loading="lazy"
        decoding="async"
        draggable="false"
      />
      <div v-else class="plugin-logo-img logo-placeholder" aria-hidden="true">{{ (plugin.title || plugin.name).slice(0, 1) }}</div>
    </div>
    <div class="plugin-info" role="button" tabindex="0" @keydown.enter.prevent="$emit('click')" @keydown.space.prevent="$emit('click')">
      <div class="plugin-name">{{ plugin.title || plugin.name }}</div>
      <div class="plugin-description" :title="plugin.description">
        {{ plugin.description }}
      </div>
    </div>
    <div class="plugin-action">
      <button class="icon-btn open-btn" :disabled="busy || !plugin.enabled" type="button" :aria-label="plugin.enabled === false ? '已停用' : '打开'" :title="plugin.enabled === false ? '已停用' : '打开'" @click.stop="$emit('open')">
        <svg
          xmlns="http://www.w3.org/2000/svg"
          width="14"
          height="14"
          viewBox="0 0 24 24"
          fill="none"
          stroke="currentColor"
          stroke-width="2"
          stroke-linecap="round"
          stroke-linejoin="round"
        >
          <polygon points="5 3 19 12 5 21 5 3"></polygon>
        </svg>
      </button>
    </div>
  </div>
</template>

<style scoped>
.plugin-card {
  display: flex;
  align-items: center;
  padding: 12px 14px;
  cursor: pointer;
  transition: all 0.2s;
  min-width: 0;
}

.plugin-card:hover {
  background: var(--hover-bg);
  transform: translateX(2px);
}

.plugin-icon {
  flex-shrink: 0;
  margin-right: 12px;
}

.plugin-logo-img {
  width: 48px;
  height: 48px;
  border-radius: 8px;
  object-fit: cover;
}

.plugin-info {
  flex: 1;
  min-width: 0;
}

.plugin-name {
  font-size: 14px;
  font-weight: 600;
  color: var(--text-color);
  margin-bottom: 4px;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}

.plugin-description {
  font-size: 12px;
  color: var(--text-secondary);
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}

.plugin-action {
  flex-shrink: 0;
  margin-left: 10px;
}

/* 图标按钮颜色样式 */
.open-btn {
  color: var(--primary-color);
}

.open-btn:hover:not(:disabled) {
  background: var(--primary-light-bg);
}

.logo-placeholder { display: grid; place-items: center; background: var(--primary-gradient); color: white; font-weight: 600; }
</style>
