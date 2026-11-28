<!-- Ported from ZTools (MIT), a4d0459. See licenses/ZTools-MIT.txt. -->
<script setup>
import { computed, onMounted, ref, watch } from "vue";
import DetailPanel from "./DetailPanel.vue";
import PluginCard from "./PluginCard.vue";
import { launcherHost } from "../../../host/launcher";
import { pluginHost } from "../../../host/plugin";

const props = defineProps({ query: { type: String, default: "" } });
const emit = defineEmits(["notice"]);
const report = (...args) => emit("notice", ...args);
const installed = ref([]);
const selectedName = ref(null);
const selectedPlugin = computed(() => installed.value.find((plugin) => plugin.name === selectedName.value));
const filtered = computed(() => {
  const query = props.query.trim().toLowerCase();
  return installed.value.filter((plugin) => !query ||
    [plugin.name, plugin.title, plugin.description, plugin.author].some((field) => field.toLowerCase().includes(query)));
});
const exampleInstalled = computed(() => installed.value.some((plugin) => plugin.name === "wtools-text-workbench"));
const loading = ref(true);
const busy = ref(false);
const removeDialog = ref(null);
const removing = ref(null);
watch(() => props.query, () => { selectedName.value = null; });

async function load() {
  try {
    const { installed: plugins, note } = await pluginHost.list();
    installed.value = plugins;
    if (note) report(note, true);
  } catch (error) {
    report(error, true);
  } finally {
    loading.value = false;
  }
}
onMounted(load);

async function perform(action, reload = true) {
  if (busy.value) return;
  busy.value = true;
  report();
  try {
    await action();
    if (reload) await load();
  } catch (error) {
    report(error, true);
  } finally {
    busy.value = false;
  }
}

function installExample() {
  return perform(async () => {
    const plugin = await pluginHost.installExample();
    report(plugin.title + " 已安装");
  });
}

function importPlugin() {
  return perform(async () => {
    const plugin = await pluginHost.importPackage();
    if (plugin) report(plugin.title + " 已导入");
  });
}

function registerDevelopment() {
  return perform(async () => {
    const plugin = await pluginHost.registerDevelopment();
    if (plugin) {
      selectedName.value = plugin.name;
      report(plugin.title + " 的开发目录已注册");
    }
  });
}

function reloadDevelopment(plugin) {
  return perform(async () => {
    const updated = await pluginHost.reloadDevelopment(plugin.id);
    report(updated.title + " 已从开发目录重载");
  });
}

function openPlugin(plugin) {
  return perform(async () => {
    await pluginHost.openPlugin(plugin.id);
    await launcherHost.hide();
  }, false);
}

function togglePlugin(plugin) {
  return perform(async () => {
    await pluginHost.setEnabled(plugin.id, !plugin.enabled);
    report(plugin.title + (plugin.enabled ? " 已停用" : " 已启用"));
  });
}

function exportPlugin(plugin) {
  return perform(async () => {
    if (await pluginHost.exportPackage(plugin.id)) report(plugin.title + " 的插件包已导出");
  }, false);
}

function askRemove(plugin) {
  removing.value = plugin;
  removeDialog.value.showModal();
}

function onRemoveClose() {
  const plugin = removing.value;
  const confirmed = removeDialog.value.returnValue === "uninstall";
  removeDialog.value.returnValue = "";
  removing.value = null;
  if (confirmed && plugin) return perform(async () => {
    await pluginHost.uninstall(plugin.id);
    selectedName.value = null;
    report(plugin.title + (plugin.source === "development" ? " 已移除开发注册" : " 已卸载"));
  });
}

function navigateBack() {
  if (!selectedName.value) return false;
  selectedName.value = null;
  return true;
}

const sources = { builtin: "WTools 内置", market: "WTools 插件市场", ztools: "原市场安装", local: "本地导入", development: "开发目录" };

const mainPush = ref(null);
const savingMainPush = ref(false);
let mainPushRequest = 0;
watch([() => selectedPlugin.value?.id, () => selectedPlugin.value?.version], async ([id]) => {
  const request = ++mainPushRequest;
  mainPush.value = null;
  if (!id) return;
  try {
    const setting = await pluginHost.mainPush(id, null);
    if (request === mainPushRequest) mainPush.value = setting;
  } catch (error) {
    if (request === mainPushRequest) report(error, true);
  }
});

async function toggleMainPush(event) {
  const id = selectedPlugin.value?.id;
  if (!id || !mainPush.value?.supported || savingMainPush.value) return;
  const request = mainPushRequest;
  savingMainPush.value = true;
  try {
    const setting = await pluginHost.mainPush(id, !mainPush.value.enabled);
    if (request === mainPushRequest) mainPush.value = setting;
  } catch (error) {
    if (request === mainPushRequest) event.target.checked = mainPush.value.enabled;
    report(error, true);
  } finally {
    savingMainPush.value = false;
  }
}
defineExpose({
  navigateBack,
  showDetails: (name) => { selectedName.value = name; },
  isModalOpen: () => Boolean(removeDialog.value?.open),
});
</script>

<template>
  <div class="installed-plugins">
    <div class="plugin-toolbar">
      <button class="control-btn primary" type="button" :disabled="busy" aria-describedby="local-plugin-permissions" @click="importPlugin">导入插件</button>
      <button class="control-btn" type="button" :disabled="busy" aria-describedby="local-plugin-permissions" @click="registerDevelopment">注册开发目录</button>
      <button v-if="!loading && !exampleInstalled" class="control-btn" type="button" :disabled="busy" @click="installExample">安装文本工坊示例</button>
      <p id="local-plugin-permissions" class="setting-desc plugin-permissions-hint">请导入来源可信的插件。插件默认可使用宿主提供的剪贴板、文件、联网和系统操作接口，可在「权限管理」中关闭。</p>
    </div>
    <div v-show="!selectedPlugin" class="scrollable-content">
      <p v-if="loading" class="setting-desc" role="status">正在读取已安装插件…</p>
      <div v-else-if="!filtered.length" class="empty-state" role="status">
        <svg class="empty-icon" width="44" height="44" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.5" aria-hidden="true">
          <path d="M14.7 6.3a1 1 0 0 0 0 1.4l1.6 1.6a1 1 0 0 0 1.4 0l3.77-3.77a6 6 0 0 1-7.94 7.94l-6.91 6.91a2.12 2.12 0 0 1-3-3l6.91-6.91a6 6 0 0 1 7.94-7.94l-3.76 3.76z" />
        </svg>
        <p class="empty-title">{{ query.trim() ? "没有匹配的插件" : "暂无已安装插件" }}</p>
        <p class="empty-hint">{{ query.trim() ? "尝试更换搜索关键词" : "点击上方「导入插件」或前往插件市场安装" }}</p>
      </div>
      <div v-else class="plugin-grid">
        <PluginCard v-for="plugin in filtered" :key="plugin.id" :plugin="plugin" :busy="busy"
          @click="selectedName = plugin.name" @open="openPlugin(plugin)" />
      </div>
    </div>
    <Transition name="slide">
      <DetailPanel v-if="selectedPlugin" title="插件详情" @back="navigateBack">
        <header class="plugin-detail">
          <img v-if="selectedPlugin.logo" :src="selectedPlugin.logo" alt="" />
          <div>
            <h3>{{ selectedPlugin.title }}</h3>
            <p>{{ selectedPlugin.description }}</p>
            <p class="setting-desc">{{ [selectedPlugin.version, selectedPlugin.author, sources[selectedPlugin.source]].filter(Boolean).join(" · ") }}</p>
          </div>
        </header>
        <div class="detail-actions">
          <p v-if="selectedPlugin.developmentDir" class="setting-desc development-path" :title="selectedPlugin.developmentDir">
            {{ selectedPlugin.developmentDir }}
          </p>
          <button class="control-btn" type="button" :disabled="busy || selectedPlugin.enabled === false" @click="openPlugin(selectedPlugin)">打开</button>
          <button v-if="selectedPlugin.source === 'development'" class="control-btn" type="button"
            :disabled="busy" @click="reloadDevelopment(selectedPlugin)">重载目录</button>
          <p v-if="selectedPlugin.unavailableReason" class="setting-desc development-path">{{ selectedPlugin.unavailableReason }}</p>
          <button v-else class="control-btn" type="button" :disabled="busy" @click="togglePlugin(selectedPlugin)">{{ selectedPlugin.enabled ? "停用" : "启用" }}</button>
          <button class="control-btn" type="button" :disabled="busy" @click="exportPlugin(selectedPlugin)">导出插件包</button>
          <button v-if="selectedPlugin.removable" class="control-btn danger" type="button" :disabled="busy" @click="askRemove(selectedPlugin)">
            {{ selectedPlugin.source === 'development' ? '移除注册' : '卸载' }}
          </button>
          <label v-if="mainPush?.supported" class="main-push-setting">
            <input type="checkbox" :checked="mainPush.enabled"
              :disabled="savingMainPush || busy || !selectedPlugin.enabled" @change="toggleMainPush" />
            <span>搜索栏推送 <small>将匹配的搜索词或粘贴文本交给此插件</small></span>
          </label>
        </div>
      </DetailPanel>
    </Transition>
    <dialog ref="removeDialog" aria-label="卸载插件" @close="onRemoveClose">
      <p v-if="removing?.source === 'development'">移除「{{ removing.title }}」的开发注册？开发目录与插件本地数据会保留。</p>
      <p v-else>卸载「{{ removing?.title }}」并从启动器移除命令？插件本地数据会保留。</p>
      <form method="dialog" class="dialog-actions">
        <button class="control-btn" value="cancel" autofocus>取消</button>
        <button class="control-btn danger" value="uninstall">{{ removing?.source === 'development' ? '移除注册' : '卸载' }}</button>
      </form>
    </dialog>
  </div>
</template>

<style scoped>
.installed-plugins { position: relative; height: 100%; display: flex; flex-direction: column; overflow: hidden; background: var(--bg-color); }
.scrollable-content { flex: 1; min-height: 0; overflow-y: auto; padding: 20px; background: var(--bg-color); }
.plugin-grid { display: grid; grid-template-columns: repeat(auto-fit, minmax(min(220px, 100%), 1fr)); gap: 12px; }
.plugin-toolbar, .detail-actions { padding: 12px 20px; display: flex; flex-wrap: wrap; align-items: center; gap: 8px; }
.plugin-toolbar { border-bottom: 1px solid var(--divider-color); }
.plugin-permissions-hint { flex-basis: 100%; margin: 0; }
.plugin-detail { display: flex; align-items: flex-start; gap: 12px; padding: 16px 20px; }
.plugin-detail img { width: 52px; height: 52px; object-fit: contain; border-radius: 10px; }
.plugin-detail h3, .plugin-detail p { margin: 0 0 6px; overflow-wrap: anywhere; }
.development-path { flex: 0 0 100%; overflow-wrap: anywhere; }
.main-push-setting { display: flex; align-items: center; flex: 1 0 100%; gap: 8px; font-size: 13px; }
.main-push-setting small { margin-left: 6px; color: var(--text-secondary); }
</style>
