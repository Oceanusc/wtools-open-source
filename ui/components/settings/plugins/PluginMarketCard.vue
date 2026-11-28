<script setup lang="ts">
import type { MarketEntry } from "../../../host/plugin";

defineProps<{ entry: MarketEntry; label: string; disabled: boolean; featured?: boolean }>();
defineEmits<{ details: []; action: [] }>();
</script>

<template>
  <article class="market-card" :class="{ 'market-card--featured': featured }">
    <button class="market-card-details" type="button" @click="$emit('details')">
      <span class="market-card-icon" aria-hidden="true">
        <img v-if="entry.logo" :src="entry.logo" alt="" loading="lazy" />
        <span v-else>{{ entry.title.slice(0, 1) }}</span>
      </span>
      <span class="market-card-copy">
        <strong :title="entry.title">{{ entry.title }}</strong>
        <span class="market-card-description">{{ entry.description }}</span>
      </span>
    </button>
    <button class="control-btn market-card-action"
      :class="{ primary: entry.action === 'install' || entry.action === 'update' }"
      type="button" :disabled="disabled || entry.action === 'unavailable'"
      :aria-label="label + ' ' + entry.title" :title="entry.reason || undefined"
      @click="$emit('action')">{{ label }}</button>
  </article>
</template>

<style scoped>
.market-card {
  min-width: 0;
  display: flex;
  align-items: center;
  gap: 5px;
  min-height: 72px;
  padding: 5px 10px 5px 5px;
  background: var(--card-bg);
  border: 1px solid var(--divider-color);
  border-radius: 8px;
}
.market-card--featured {
  min-height: 100px;
  padding: 7px 12px 7px 7px;
  background: var(--market-feature);
  border-radius: 12px;
}
.market-card:has(.market-card-details:hover) { background: var(--market-card-hover); }
.market-card-details {
  min-width: 0;
  flex: 1;
  align-self: stretch;
  display: flex;
  gap: 10px;
  align-items: center;
  padding: 8px;
  border: 0;
  border-radius: 6px;
  background: transparent;
  color: inherit;
  text-align: left;
  cursor: pointer;
}
.market-card-icon {
  flex: 0 0 38px;
  width: 38px;
  height: 38px;
  display: grid;
  place-items: center;
  border-radius: 8px;
  background: var(--market-glyph-bg);
  color: var(--market-glyph-text);
  font-size: 16px;
  font-weight: 650;
}
.market-card--featured .market-card-icon {
  flex-basis: 44px;
  width: 44px;
  height: 44px;
  border-radius: 10px;
  font-size: 17px;
}
.market-card-icon img { width: 100%; height: 100%; object-fit: contain; border-radius: inherit; }
.market-card-copy { display: grid; gap: 3px; min-width: 0; }
.market-card-copy strong { overflow: hidden; text-overflow: ellipsis; white-space: nowrap; font-size: 14px; }
.market-card--featured .market-card-copy strong { font-size: 16px; }
.market-card-description {
  display: -webkit-box;
  overflow: hidden;
  -webkit-box-orient: vertical;
  -webkit-line-clamp: 2;
  overflow-wrap: anywhere;
  color: var(--text-secondary);
  font-size: 12px;
  line-height: 1.45;
}
.market-card-action { flex: 0 0 auto; min-width: 46px; min-height: 32px; font-size: 13px; }
.market-card-action:not(.primary):not(:disabled):hover { background: var(--hover-bg); }
</style>
