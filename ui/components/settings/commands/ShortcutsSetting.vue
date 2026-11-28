<script setup>
import { computed, onMounted, ref } from "vue";
import { settingsHost } from "../../../host/settings";
import { launcherHost } from "../../../host/launcher";

const props = defineProps({ query: { type: String, default: "" }, hotkey: String });
const emit = defineEmits(["notice", "editShortcut", "openCommands"]);
const activeTab = ref("global");
const snapshot = ref({ launcherHotkey: "", commandHotkeys: [], aliases: [] });
const loading = ref(true);

const q = computed(() => props.query.trim().toLowerCase());
const filteredCommandHotkeys = computed(() =>
  snapshot.value.commandHotkeys.filter((item) =>
    !q.value || item.commandId.toLowerCase().includes(q.value) || item.shortcut.toLowerCase().includes(q.value)
  )
);
const filteredAliases = computed(() =>
  snapshot.value.aliases.filter((item) =>
    !q.value || item.commandId.toLowerCase().includes(q.value)
      || item.aliases.some((alias) => alias.toLowerCase().includes(q.value))
  )
);

async function load() {
  loading.value = true;
  try {
    snapshot.value = await settingsHost.shortcuts();
  } catch (error) {
    emit("notice", error, true);
  } finally {
    loading.value = false;
  }
}

async function clearCommandShortcut(commandId) {
  try {
    await launcherHost.setShortcut({
      combination: "",
      revision: null,
      index: null,
      commandId,
      copySelection: null,
    });
    await load();
    emit("notice", "已移除应用快捷键");
  } catch (error) {
    emit("notice", error, true);
  }
}

onMounted(load);
</script>

<template>
  <section class="content-panel module-panel" aria-label="快捷键">
    <div class="module-topbar">
      <div class="tab-group" role="tablist">
        <button type="button" class="tab-btn" :class="{ active: activeTab === 'global' }" @click="activeTab = 'global'">
          全局快捷键
        </button>
        <button type="button" class="tab-btn" :class="{ active: activeTab === 'commands' }" @click="activeTab = 'commands'">
          应用快捷键 <span class="tab-count">{{ filteredCommandHotkeys.length }}</span>
        </button>
        <button type="button" class="tab-btn" :class="{ active: activeTab === 'aliases' }" @click="activeTab = 'aliases'">
          指令别名 <span class="tab-count">{{ filteredAliases.length }}</span>
        </button>
      </div>
      <div class="setting-control">
        <button type="button" class="control-btn" @click="activeTab === 'global' ? emit('editShortcut') : emit('openCommands')">
          {{ activeTab === 'global' ? '修改呼出快捷键' : '前往所有指令配置' }}
        </button>
      </div>
    </div>

    <div v-if="activeTab === 'global'" class="module-list">
      <div class="card module-card">
        <div class="module-card-info">
          <span class="module-card-title">呼出 WTools 主窗口</span>
          <span class="setting-desc">全局快捷键，支持组合键与双击修饰键</span>
        </div>
        <div class="setting-control">
          <kbd class="shortcut-kbd">{{ hotkey || snapshot.launcherHotkey }}</kbd>
          <button type="button" class="control-btn" @click="emit('editShortcut')">修改</button>
        </div>
      </div>
    </div>

    <div v-else-if="activeTab === 'commands'" class="module-list">
      <div v-if="!loading && !filteredCommandHotkeys.length" class="empty-state">
        <p class="empty-title">暂无应用快捷键</p>
        <p class="empty-hint">可在「所有指令」中为任意命令绑定专属快捷键</p>
      </div>
      <div v-for="item in filteredCommandHotkeys" :key="item.commandId" class="card module-card">
        <div class="module-card-info">
          <span class="module-card-title">{{ item.commandId }}</span>
        </div>
        <div class="setting-control">
          <kbd class="shortcut-kbd">{{ item.shortcut }}</kbd>
          <button type="button" class="control-btn danger" @click="clearCommandShortcut(item.commandId)">移除</button>
        </div>
      </div>
    </div>

    <div v-else class="module-list">
      <div v-if="!loading && !filteredAliases.length" class="empty-state">
        <p class="empty-title">暂无指令别名</p>
        <p class="empty-hint">可在「所有指令」中为命令添加自定义搜索别名</p>
      </div>
      <div v-for="item in filteredAliases" :key="item.commandId" class="card module-card">
        <div class="module-card-info">
          <span class="module-card-title">{{ item.commandId }}</span>
          <span class="setting-desc">{{ item.aliases.join(" · ") }}</span>
        </div>
      </div>
    </div>
  </section>
</template>

<style scoped>
.module-panel { background: var(--bg-color); padding: 20px; display: flex; flex-direction: column; gap: 16px; }
.module-topbar { display: flex; align-items: center; justify-content: space-between; flex-wrap: wrap; gap: 12px; }
.module-list { display: flex; flex-direction: column; gap: 8px; }
.module-card { display: flex; align-items: center; justify-content: space-between; gap: 12px; }
.module-card-info { display: flex; flex-direction: column; gap: 4px; min-width: 0; }
.module-card-title { font-size: 14px; font-weight: 500; overflow-wrap: anywhere; }
.shortcut-kbd {
  padding: 4px 10px; border: 1px solid var(--control-border); border-radius: 6px;
  background: var(--control-bg); font-size: 12px; font-weight: 500;
}
</style>
