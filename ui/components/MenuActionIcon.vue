<script setup>
import ztoolsIcons from "../assets/ztools-icons.js";

defineProps({ name: { type: String, required: true } });

const paths = {
  search: "M15 15l5 5M17 10.5a6.5 6.5 0 1 1-13 0 6.5 6.5 0 0 1 13 0Z",
  panel: "M3 3h18v18H3zM3 8h18M8 8v13",
  minimize: "M5 17h14",
  quit: "M11 5H4v14h7M9 12h11m-4-4 4 4-4 4",
  open: "M12 5H4v15h15v-8m-9 2 9-9m-5 0h5v5",
  folder: "M3 8V6h7l2 2h9v12H3zM3 11h18",
  cancel: "M6 6l12 12M18 6 6 18",
  unpin: "M3 3l18 18M7 7v5l-3 3h11M10 4h8m-2 0v6M10 15v6",
};
</script>

<template>
  <span v-if="ztoolsIcons[name]" class="action-icon" aria-hidden="true" v-html="ztoolsIcons[name]"></span>
  <svg v-else class="action-icon" viewBox="0 0 24 24" fill="none" aria-hidden="true">
    <path :d="paths[name]" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" />
  </svg>
</template>

<style scoped>
.action-icon { display: block; width: 16px; height: 16px; flex: none; }
.action-icon :deep(svg) { display: block; width: 100%; height: 100%; }
</style>
