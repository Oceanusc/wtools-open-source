<script setup lang="ts">
import { computed, onBeforeUnmount, ref } from "vue";
import type { FilePage } from "../host/localSearch";

const props = defineProps<{
  phase: Exclude<FilePage["status"], "ready"> | "setup" | "drive";
  drive: string;
}>();
defineEmits<{ stop: [] }>();

const started = performance.now();
const seconds = ref(0);
const timer = setInterval(() => {
  seconds.value = Math.floor((performance.now() - started) / 1000);
}, 1000);
onBeforeUnmount(() => clearInterval(timer));

const elapsed = computed(() => `${Math.floor(seconds.value / 60)}:${String(seconds.value % 60).padStart(2, "0")}`);
const stage = computed(() => {
  switch (props.phase) {
    case "setup": return { step: 1, title: "正在更新索引设置", hint: "正在保存配置并重新启动内置引擎。" };
    case "starting": return { step: 1, title: "正在启动 Everything", hint: "引擎连接后会自动检查索引。" };
    case "indexing": return {
      step: 2,
      title: "正在加载或建立索引",
      hint: seconds.value < 120
        ? "首次扫描整盘可能需要几分钟。进度按步骤更新，索引就绪后会自动搜索。"
        : "仍在自动检查索引状态。可最小化窗口继续等待，或在「索引设置」中缩小扫描范围。",
    };
    case "unresponsive": return { step: 2, title: "正在等待 Everything 响应", hint: "暂时无法读取索引状态，每 5 秒自动重试。" };
    case "drive": return { step: 3, title: `正在等待 ${props.drive}: 盘的结果`, hint: "索引已加载，正在检查该盘是否已有文件。" };
    case "indexed": return { step: 3, title: "正在查询文件", hint: "索引已就绪，正在读取搜索结果。" };
    case "queryTimeout": return { step: 3, title: "正在重试查询", hint: "索引已就绪，Everything 暂未返回结果。" };
  }
});
const percent = computed(() => Math.round((stage.value.step - 1) / 3 * 100));
</script>

<template>
  <div class="index-progress">
    <div class="ring" role="progressbar" aria-label="本地搜索流程进度" aria-valuemin="0" aria-valuemax="100"
      :aria-valuenow="percent" :aria-valuetext="`${percent}%，${stage.title}`">
      <svg viewBox="0 0 100 100" aria-hidden="true">
        <circle cx="50" cy="50" r="45" />
        <circle class="current" cx="50" cy="50" r="45" transform="rotate(-90 50 50)"
          pathLength="100" stroke-dasharray="100" :stroke-dashoffset="100 - percent"
          :stroke-linecap="percent ? 'round' : 'butt'" />
      </svg>
      <div aria-hidden="true">{{ percent }}%<small>流程进度</small></div>
    </div>
    <strong role="status">{{ stage.title }}</strong>
    <span class="elapsed">已等待 {{ elapsed }}</span>
    <p>本地文件搜索基于 Everything 实现。<br />{{ stage.hint }}</p>
    <button v-if="phase !== 'setup'" type="button" @click="$emit('stop')">停止等待</button>
  </div>
</template>

<style scoped>
.index-progress { display: flex; flex-direction: column; align-items: center; justify-content: center; min-height: 100%; padding: 24px; text-align: center; color: var(--muted); }
.ring { position: relative; display: grid; place-items: center; width: 96px; height: 96px; margin-bottom: 18px; font-size: 26px; font-weight: 600; color: var(--accent); }
.ring small { display: block; font-size: 12px; font-weight: 500; color: var(--muted); }
.ring svg { position: absolute; inset: 0; width: 100%; height: 100%; fill: none; stroke: var(--line); stroke-width: 5; }
.current { stroke: var(--accent); }
@media (prefers-reduced-motion: no-preference) {
  .current { transition: stroke-dashoffset .3s ease; animation: pulse 1.6s ease-in-out infinite alternate; }
  @starting-style { .current { stroke-dashoffset: 100; } }
}
@keyframes pulse { from { opacity: .55; } to { opacity: 1; } }
strong { color: var(--ink); font-size: 15px; }
.elapsed { margin-top: 6px; font-variant-numeric: tabular-nums; }
p { margin: 12px 0; line-height: 1.6; }
button { padding: 6px 12px; border-radius: 6px; color: var(--accent); font: inherit; }
button:hover { background: var(--active); }
button:focus-visible { outline: 2px solid var(--accent); }
</style>
