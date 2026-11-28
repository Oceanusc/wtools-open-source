<script setup>
import { computed, onMounted, ref } from "vue";
import { settingsHost } from "../../../host/settings";
import { pluginHost } from "../../../host/plugin";
import { useSettingsCollection } from "../../../settings/useSettingsCollection.js";

const props = defineProps({ query: { type: String, default: "" } });
const emit = defineEmits(["notice"]);
const plugins = ref([]);
const loadState = ref("loading");
const { items: permissions, load: loadPermissions, mutate: persistPermissions } = useSettingsCollection({
  read: () => settingsHost.permissions(),
  write: (value) => settingsHost.permissions(value),
  report: (...args) => emit("notice", ...args),
});
const capabilityList = [
  { key: "clipboard", label: "剪贴板输入与写入" },
  { key: "filesystem", label: "宿主文件接口" },
  { key: "network", label: "网络请求" },
  { key: "shell", label: "系统操作与外链" },
];

const filtered = computed(() => {
  const q = props.query.trim().toLowerCase();
  return plugins.value.filter((p) =>
    !q || [p.title, p.name, p.description].some((v) => (v || "").toLowerCase().includes(q))
  );
});

async function load() {
  loadState.value = "loading";
  try {
    const [{ installed }, loaded] = await Promise.all([
      pluginHost.list(),
      loadPermissions(),
    ]);
    plugins.value = installed;
    loadState.value = loaded ? "ready" : "error";
  } catch (error) {
    loadState.value = "error";
    emit("notice", error, true);
  }
}

function hasPermission(pluginName, cap) {
  return (permissions.value[pluginName] ?? capabilityList.map((c) => c.key)).includes(cap);
}

async function togglePermission(pluginName, cap) {
  return persistPermissions((config) => {
    const current = config[pluginName] ?? capabilityList.map((c) => c.key);
    const next = current.includes(cap) ? current.filter((c) => c !== cap) : [...current, cap];
    return { ...config, [pluginName]: next };
  });
}

onMounted(load);
</script>

<template>
  <section class="content-panel module-panel" aria-label="权限管理">
    <p class="setting-desc">控制插件的宿主 API，修改后即时生效。关闭网络权限会取消该插件正在进行的宿主网络请求。</p>
    <div v-if="loadState === 'loading'" class="empty-state" role="status">正在读取插件权限…</div>
    <div v-else-if="loadState === 'error'" class="empty-state" role="status">
      <p class="empty-title">无法读取插件权限</p>
      <button type="button" class="control-btn" @click="load">重试</button>
    </div>
    <div v-else-if="!filtered.length" class="empty-state">
      <p class="empty-title">{{ plugins.length ? "没有匹配的插件" : "暂无已安装插件" }}</p>
    </div>
    <div v-else class="module-list">
      <div v-for="plugin in filtered" :key="plugin.id" class="card perm-card">
        <div class="perm-header">
          <span class="module-card-title">{{ plugin.title || plugin.name }}</span>
          <span class="setting-desc">{{ plugin.name }}</span>
        </div>
        <div class="perm-tags">
          <button
            v-for="cap in capabilityList"
            :key="cap.key"
            type="button"
            class="perm-pill"
            :class="{ active: hasPermission(plugin.name, cap.key) }"
            @click="togglePermission(plugin.name, cap.key)"
          >
            {{ cap.label }} {{ hasPermission(plugin.name, cap.key) ? "✓" : "" }}
          </button>
        </div>
      </div>
    </div>
  </section>
</template>

<style scoped>
.module-panel { background: var(--bg-color); padding: 20px; display: flex; flex-direction: column; gap: 12px; }
.module-list { display: flex; flex-direction: column; gap: 10px; }
.perm-card { display: flex; flex-direction: column; gap: 10px; }
.perm-header { display: flex; align-items: baseline; gap: 8px; }
.module-card-title { font-size: 14px; font-weight: 500; }
.perm-tags { display: flex; flex-wrap: wrap; gap: 8px; }
.perm-pill {
  padding: 4px 10px; border-radius: 14px; font-size: 12px;
  border: 1px solid var(--control-border); background: var(--control-bg); color: var(--text-secondary);
  transition: all 0.15s ease;
}
.perm-pill.active {
  background: var(--active-bg); color: var(--primary-color); border-color: var(--primary-color); font-weight: 500;
}
</style>
