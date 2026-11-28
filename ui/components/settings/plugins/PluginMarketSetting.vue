<script setup lang="ts">
import { computed, onBeforeUnmount, onMounted, ref, watch } from "vue";
import DetailPanel from "./DetailPanel.vue";
import PluginMarketCard from "./PluginMarketCard.vue";
import { listen } from "../../../host/index.js";
import { launcherHost } from "../../../host/launcher";
import { pluginHost, type MarketCategory, type MarketEntry } from "../../../host/plugin";
import icons from "../../../assets/ztools-icons.js";

const props = withDefaults(defineProps<{ query?: string }>(), { query: "" });
const emit = defineEmits<{ notice: [message?: unknown, error?: boolean]; manage: [name: string] }>();

const categories: Record<MarketCategory, string> = {
  text: "文本处理",
  productivity: "效率工具",
  system: "系统工具",
  network: "网络工具",
  development: "开发工具",
  media: "影音图像",
  other: "其他",
};
const sourceNames: Record<MarketEntry["source"], string> = {
  example: "WTools 示例",
  market: "WTools 官方目录",
};
const actionNames: Record<MarketEntry["action"], string> = {
  install: "安装",
  update: "更新",
  open: "打开",
  manage: "管理",
  unavailable: "不兼容",
};

const entries = ref<MarketEntry[]>([]);
const loading = ref(false);
const busyName = ref<string | null>(null);
const catalogNote = ref<string | null>(null);
const loadError = ref("");
const category = ref<MarketCategory | "all">("all");
const selectedName = ref<string | null>(null);
const selected = computed(() => entries.value.find((entry) => entry.name === selectedName.value));
const query = computed(() => props.query.trim().toLowerCase());
const availableCategories = computed(() => {
  const present = new Set(entries.value.map((entry) => entry.category));
  return (Object.keys(categories) as MarketCategory[]).filter((key) => present.has(key));
});
const groups = computed<{ title: string; entries: MarketEntry[]; featured?: boolean }[]>(() => {
  const ordered = [...entries.value].sort((a, b) => a.title.localeCompare(b.title, "zh-CN"));
  if (query.value) {
    const matches = ordered.filter((entry) =>
      [entry.name, entry.title, entry.description, entry.author, categories[entry.category]]
        .some((field) => field.toLowerCase().includes(query.value)));
    return [{ title: "搜索结果", entries: matches }];
  }
  if (category.value !== "all") {
    return [{ title: categories[category.value], entries: ordered.filter((entry) => entry.category === category.value) }];
  }
  const featured = entries.value.filter((entry) => entry.featured).slice(0, 6);
  const featuredNames = new Set(featured.map((entry) => entry.name));
  const recent = ordered.filter((entry) => entry.publishedAt > 0 && !featuredNames.has(entry.name))
    .sort((a, b) => b.publishedAt - a.publishedAt).slice(0, 6);
  const highlighted = new Set([...featured, ...recent].map((entry) => entry.name));
  return [
    { title: "精选插件", entries: featured, featured: true },
    { title: "最近更新", entries: recent },
    {
      title: highlighted.size ? "更多插件" : "全部插件",
      entries: ordered.filter((entry) => !highlighted.has(entry.name)),
    },
  ].filter((group) => group.entries.length);
});

watch(query, () => { selectedName.value = null; });

async function load(refresh: boolean) {
  if (loading.value) return;
  loading.value = true;
  loadError.value = "";
  try {
    const { entries: plugins, note } = await pluginHost.marketList(refresh);
    entries.value = plugins;
    catalogNote.value = note;
    if (!selected.value) selectedName.value = null;
    if (category.value !== "all" && !availableCategories.value.includes(category.value)) category.value = "all";
  } catch (error) {
    loadError.value = String(error);
  } finally {
    loading.value = false;
  }
}

let unlistenIcon: (() => void) | null = null;
let disposed = false;

onMounted(async () => {
  const stop = await listen("plugin-market-icon", ({ payload }: { payload: { name: string; version: string; logo: string } }) => {
    const target = entries.value.find((entry) => entry.name === payload.name && entry.version === payload.version);
    if (target && !target.logo) target.logo = payload.logo;
  });
  if (disposed) {
    stop();
    return;
  }
  unlistenIcon = stop;
  await load(true);
});

onBeforeUnmount(() => {
  disposed = true;
  unlistenIcon?.();
  unlistenIcon = null;
});

function actionLabel(entry: MarketEntry) {
  if (busyName.value === entry.name) {
    if (entry.action === "update") return "更新中…";
    if (entry.action === "install") return "安装中…";
  }
  return actionNames[entry.action];
}

function navigateBack() {
  if (selectedName.value) {
    selectedName.value = null;
    return true;
  }
  if (!query.value && category.value !== "all") {
    category.value = "all";
    return true;
  }
  return false;
}

async function runAction(entry: MarketEntry) {
  if (busyName.value || loading.value || entry.action === "unavailable") return;
  if (entry.action === "manage") {
    if (entry.installedName) emit("manage", entry.installedName);
    return;
  }
  busyName.value = entry.name;
  emit("notice");
  try {
    if (entry.action === "open") {
      if (entry.installedId) {
        await pluginHost.openPlugin(entry.installedId);
        await launcherHost.hide();
      }
    } else {
      const plugin = entry.source === "example"
        ? await pluginHost.installExample()
        : await pluginHost.marketInstall(entry.name, entry.version);
      await load(false);
      emit("notice", plugin.title + (entry.action === "update" ? " 已更新" : " 已安装"));
    }
  } catch (error) {
    emit("notice", error, true);
    await load(false);
  } finally {
    busyName.value = null;
  }
}

defineExpose({ navigateBack });
</script>

<template>
  <div class="plugin-market">
    <div v-show="!selected" class="market-browse">
      <header class="market-toolbar">
        <h2>插件市场</h2>
        <button class="control-btn with-action-icon market-refresh" type="button" :disabled="loading || !!busyName"
          @click="load(true)">
          <span class="control-icon" aria-hidden="true" v-html="icons.refresh"></span>
          {{ loading ? "刷新中…" : "刷新目录" }}
        </button>
      </header>

      <div v-if="!query && availableCategories.length" class="market-categories" role="group" aria-label="插件分类">
        <button type="button" :aria-pressed="category === 'all'" @click="category = 'all'">全部</button>
        <button v-for="key in availableCategories" :key="key" type="button"
          :aria-pressed="category === key" @click="category = key">{{ categories[key] }}</button>
      </div>

      <div class="market-scroll" :aria-busy="loading || !!busyName">
        <p v-if="loadError || catalogNote" class="market-note" role="status">{{ loadError || catalogNote }}</p>
        <p v-if="loading && !entries.length" class="setting-desc" role="status">正在读取插件目录…</p>
        <p v-else-if="!entries.length && !loadError" class="setting-desc" role="status">暂无可浏览的插件</p>

        <section v-for="group in groups" :key="group.title" class="market-section">
          <h3>{{ group.title }}</h3>
          <p v-if="!group.entries.length" class="setting-desc" role="status">没有匹配的插件</p>
          <div v-else class="market-grid">
            <PluginMarketCard v-for="entry in group.entries" :key="entry.name" :entry="entry"
              :label="actionLabel(entry)" :disabled="loading || !!busyName" :featured="group.featured"
              @details="selectedName = entry.name" @action="runAction(entry)" />
          </div>
        </section>
      </div>
    </div>

    <Transition name="slide">
      <DetailPanel v-if="selected" title="插件详情" @back="navigateBack">
        <div class="market-detail">
          <header class="market-detail-header">
            <div class="market-detail-icon" aria-hidden="true">
              <img v-if="selected.logo" :src="selected.logo" alt="" />
              <span v-else>{{ selected.title.slice(0, 1) }}</span>
            </div>
            <div class="market-detail-title">
              <h3>{{ selected.title }}</h3>
              <p>{{ categories[selected.category] }} · {{ sourceNames[selected.source] }}</p>
            </div>
            <button class="control-btn" :class="{ primary: selected.action === 'install' || selected.action === 'update' }"
              type="button" :disabled="selected.action === 'unavailable' || loading || !!busyName"
              @click="runAction(selected)">{{ actionLabel(selected) }}</button>
          </header>
          <p v-if="selected.description" class="market-description">{{ selected.description }}</p>
          <dl class="market-meta">
            <div v-if="selected.author"><dt>作者</dt><dd>{{ selected.author }}</dd></div>
            <div><dt>版本</dt><dd>{{ selected.version }}</dd></div>
            <div v-if="selected.installedVersion && selected.installedVersion !== selected.version">
              <dt>已安装版本</dt><dd>{{ selected.installedVersion }}</dd>
            </div>
            <div v-if="selected.minWtoolsVersion"><dt>最低 WTools 版本</dt><dd>{{ selected.minWtoolsVersion }}</dd></div>
          </dl>
          <p v-if="selected.reason" class="market-note" role="status">{{ selected.reason }}</p>
          <button v-if="selected.installedName && selected.action !== 'manage'" class="control-btn"
            type="button" :disabled="!!busyName" @click="emit('manage', selected.installedName)">在已安装插件中查看</button>
        </div>
      </DetailPanel>
    </Transition>
  </div>
</template>

<style scoped>
.plugin-market, .market-browse { height: 100%; min-height: 0; }
.plugin-market {
  position: relative;
  overflow: hidden;
  --market-surface: var(--bg-color);
  --market-feature: var(--card-bg);
  --market-card-hover: var(--hover-bg);
  --market-glyph-bg: var(--active-bg);
  --market-glyph-text: var(--primary-color);
}
.plugin-market :deep(button:focus-visible) { outline-color: var(--primary-color); }
.market-browse { display: flex; flex-direction: column; }
.market-toolbar {
  flex: 0 0 auto;
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 10px;
  padding: 14px 20px 10px;
  background: var(--bg-color);
}
.market-toolbar h2, .market-section h3, .market-detail-title h3 { margin: 0; }
.market-toolbar h2 { font-size: 16px; font-weight: 600; line-height: 1.3; }
.market-refresh { min-height: 32px; padding-inline: 10px; }
.market-refresh .control-icon { font-size: 13px; }
.market-scroll {
  flex: 1;
  min-height: 0;
  overflow: auto;
  padding: 16px 20px 20px;
  border-top: 1px solid var(--divider-color);
  background: var(--market-surface);
}
.market-categories {
  display: flex;
  flex: 0 0 auto;
  flex-wrap: wrap;
  gap: 4px;
  padding: 0 20px 12px;
  background: var(--bg-color);
}
.market-categories button {
  min-height: 32px;
  padding: 5px 12px;
  border-radius: 6px;
  font-size: 13px;
  color: var(--text-secondary);
  transition: all 0.2s ease;
}
.market-categories button:hover { background: var(--hover-bg); color: var(--text-color); }
.market-categories button[aria-pressed="true"] {
  background: var(--active-bg);
  color: var(--primary-color);
  font-weight: 500;
}
.market-section { margin-bottom: 22px; }
.market-section:last-child { margin-bottom: 0; }
.market-section h3 { margin-bottom: 10px; font-size: 14px; font-weight: 600; color: var(--primary-color); }
.market-grid { display: grid; grid-template-columns: repeat(auto-fit, minmax(min(250px, 100%), 1fr)); gap: 10px; }
.market-note {
  margin: 0 0 12px;
  padding: 8px 12px;
  border-left: 3px solid var(--primary-color);
  border-radius: 4px;
  background: var(--card-bg);
  color: var(--text-color);
  font-size: 12px;
  overflow-wrap: anywhere;
}
.market-detail { padding: 18px 20px 20px; }
.market-detail-header {
  display: flex;
  align-items: center;
  flex-wrap: wrap;
  gap: 12px;
  padding: 16px;
  border: 1px solid var(--divider-color);
  border-radius: 12px;
  background: var(--market-feature);
}
.market-detail-title { flex: 1; min-width: 0; overflow-wrap: anywhere; }
.market-detail-title h3 { font-size: 21px; font-weight: 650; }
.market-detail-title p { margin: 4px 0 0; color: var(--text-secondary); font-size: 12px; }
.market-detail-icon {
  flex: 0 0 52px;
  height: 52px;
  display: grid;
  place-items: center;
  border-radius: 10px;
  background: var(--market-glyph-bg);
  color: var(--market-glyph-text);
  font-size: 20px;
  font-weight: 650;
}
.market-detail-icon img { width: 100%; height: 100%; object-fit: contain; border-radius: inherit; }
.market-description { margin: 16px 0; line-height: 1.55; white-space: pre-wrap; overflow-wrap: anywhere; }
.market-meta {
  display: grid;
  grid-template-columns: repeat(auto-fit, minmax(min(115px, 100%), 1fr));
  gap: 10px;
  margin: 16px 0;
  padding: 12px 14px;
  border: 1px solid var(--divider-color);
  border-radius: 8px;
  overflow-wrap: anywhere;
}
.market-meta dt { margin-bottom: 3px; color: var(--text-secondary); font-size: 12px; }
.market-meta dd { margin: 0; font-size: 13px; }
@media (max-width: 635px) {
  .market-toolbar, .market-categories, .market-scroll, .market-detail { padding-inline: 14px; }
}
</style>
