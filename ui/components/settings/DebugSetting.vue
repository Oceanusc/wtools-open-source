<script setup>
import { onMounted, ref } from "vue";
import { settingsHost } from "../../host/settings";

const emit = defineEmits(["notice"]);
const enabled = ref(false);
const logs = ref([]);

async function load(params = {}) {
  try {
    const res = await settingsHost.debugLogs(params.enabled ?? null, params.clear ?? null);
    enabled.value = res.enabled;
    logs.value = res.logs;
  } catch (error) {
    emit("notice", error, true);
  }
}

onMounted(() => load());
</script>

<template>
  <section class="content-panel debug-panel" aria-label="调试日志">
    <div class="debug-header">
      <div class="setting-label">
        <span class="debug-title">调试控制台</span>
        <span class="setting-desc">开启后记录最近 256 次搜索的耗时，点击刷新查看统计</span>
      </div>
      <div class="setting-control">
        <span class="setting-desc">{{ enabled ? "已启用" : "已禁用" }}</span>
        <input v-model="enabled" type="checkbox" aria-label="启用调试日志" @change="load({ enabled })" />
      </div>
    </div>

    <div v-if="!enabled" class="empty-state debug-empty">
      <svg class="empty-icon" width="44" height="44" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.5" aria-hidden="true">
        <rect x="3" y="4" width="18" height="16" rx="2" />
        <path d="M7 10l3 3-3 3M13 16h4" stroke-linecap="round" stroke-linejoin="round" />
      </svg>
      <p class="empty-hint">开启开关以查看日志和搜索耗时</p>
    </div>

    <div v-else class="debug-body">
      <div class="debug-toolbar">
        <span class="setting-desc">共 {{ logs.length }} 条日志</span>
        <div class="setting-control">
          <button type="button" class="control-btn" @click="load()">刷新</button>
          <button type="button" class="control-btn danger" @click="load({ clear: true })">清空</button>
        </div>
      </div>
      <pre class="card log-viewer">{{ logs.length ? logs.join("\n") : "暂无日志输出..." }}</pre>
    </div>
  </section>
</template>

<style scoped>
.debug-panel { background: var(--bg-color); padding: 20px; display: flex; flex-direction: column; gap: 16px; }
.debug-header { display: flex; align-items: center; justify-content: space-between; gap: 12px; }
.debug-title { font-size: 18px; font-weight: 600; color: var(--text-color); }
.debug-empty { flex: 1; }
.debug-body { display: flex; flex-direction: column; gap: 10px; flex: 1; min-height: 0; }
.debug-toolbar { display: flex; align-items: center; justify-content: space-between; }
.log-viewer {
  flex: 1; min-height: 220px; overflow: auto; margin: 0; font-family: Consolas, monospace;
  font-size: 12px; line-height: 1.5; white-space: pre-wrap; color: var(--text-color);
}
.debug-panel input[type="checkbox"] {
  appearance: none; position: relative; display: inline-block; width: 44px; height: 24px; margin: 0;
  border: 2px solid var(--control-border); border-radius: 24px; background: var(--control-bg); cursor: pointer; transition: all 0.25s ease;
}
.debug-panel input[type="checkbox"]::before {
  content: ""; position: absolute; left: 2px; top: 2px; width: 16px; height: 16px; border-radius: 50%;
  background: var(--text-color); transition: all 0.25s ease;
}
.debug-panel input[type="checkbox"]:checked {
  border-color: color-mix(in srgb, var(--primary-color), black 15%);
  background: color-mix(in srgb, var(--primary-color), black 15%);
}
.debug-panel input[type="checkbox"]:checked::before { transform: translateX(20px); background: #ffffff; }
</style>
