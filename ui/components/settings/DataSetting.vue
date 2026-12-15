<script setup>
import { onMounted, ref } from "vue";
import { settingsHost } from "../../host/settings";
import { launcherHost } from "../../host/launcher";

const emit = defineEmits(["notice"]);
const summary = ref(null);
const busy = ref(false);
const loading = ref(false);

function formatBytes(bytes) {
  if (!bytes) return "0 B";
  if (bytes < 1024) return `${bytes} B`;
  if (bytes < 1024 * 1024) return `${(bytes / 1024).toFixed(1)} KB`;
  return `${(bytes / (1024 * 1024)).toFixed(2)} MB`;
}

async function load() {
  if (loading.value) return;
  loading.value = true;
  try {
    summary.value = await settingsHost.dataSummary();
  } catch (error) {
    emit("notice", error, true);
  } finally {
    loading.value = false;
  }
}

async function clearClipboardHistory() {
  if (busy.value) return;
  busy.value = true;
  try {
    if (!await launcherHost.clearHistory("all")) return;
    await load();
    emit("notice", "已清空剪贴板历史");
  } catch (error) {
    emit("notice", error, true);
  } finally {
    busy.value = false;
  }
}

async function clearPluginCache() {
  if (busy.value || loading.value) return;
  busy.value = true;
  try {
    const { clearedBytes, skippedFiles } = await settingsHost.clearPluginCache();
    await load();
    const skipped = skippedFiles ? `，跳过 ${skippedFiles} 个正在使用或无法清理的文件` : "";
    emit("notice", `已清理 ${formatBytes(clearedBytes)} 插件缓存${skipped}`);
  } catch (error) {
    emit("notice", error, true);
  } finally {
    busy.value = false;
  }
}

onMounted(load);
</script>

<template>
  <section class="content-panel module-panel" aria-label="我的数据">
    <p v-if="loading" role="status">正在统计数据…</p>
    <button v-else-if="!summary" class="control-btn" type="button" @click="load">重新加载</button>
    <div v-if="summary" class="data-grid">
      <div class="card data-stat">
        <span class="setting-desc">总占用空间</span>
        <strong class="data-value">{{ formatBytes(summary.totalBytes) }}</strong>
      </div>
      <div class="card data-stat">
        <span class="setting-desc">配置文件大小</span>
        <strong class="data-value">{{ formatBytes(summary.stateBytes) }}</strong>
      </div>
      <div class="card data-stat">
        <span class="setting-desc">已安装插件</span>
        <strong class="data-value">{{ summary.pluginCount }} 个</strong>
      </div>
      <div class="card data-stat">
        <span class="setting-desc">剪贴板历史记录</span>
        <strong class="data-value">{{ summary.clipboardCount }} 条</strong>
      </div>
    </div>

    <div v-if="summary" class="setting-group">
      <h3 class="setting-group-title">数据目录与清理</h3>
      <div class="setting-item">
        <div class="setting-label">
          <span>本地数据目录</span>
          <span class="setting-desc">{{ summary.configDir }}</span>
        </div>
        <div class="setting-control">
          <button type="button" class="control-btn" :disabled="loading || busy" @click="load">刷新统计</button>
        </div>
      </div>
      <div class="setting-item">
        <div class="setting-label">
          <span>插件 WebView2 缓存 · {{ formatBytes(summary.pluginCacheBytes) }}</span>
          <span class="setting-desc">仅清理可重新生成的缓存，跳过运行中的插件，保留插件数据和登录状态</span>
        </div>
        <div class="setting-control">
          <button type="button" class="control-btn" :disabled="busy || loading || !summary.pluginCacheBytes" @click="clearPluginCache">
            清理缓存
          </button>
        </div>
      </div>
      <div class="setting-item">
        <div class="setting-label">
          <span>清理剪贴板历史</span>
          <span class="setting-desc">清除本地保存的所有剪贴板历史条目</span>
        </div>
        <div class="setting-control">
          <button type="button" class="control-btn danger" :disabled="busy || loading || !summary.clipboardCount" @click="clearClipboardHistory">
            清空历史
          </button>
        </div>
      </div>
    </div>
  </section>
</template>

<style scoped>
.module-panel { background: var(--bg-color); padding: 20px; display: flex; flex-direction: column; gap: 20px; }
.data-grid { display: grid; grid-template-columns: repeat(auto-fit, minmax(150px, 1fr)); gap: 12px; }
.data-stat { display: flex; flex-direction: column; gap: 6px; padding: 14px 16px; }
.data-value { font-size: 20px; font-weight: 600; color: var(--primary-color); }
</style>
