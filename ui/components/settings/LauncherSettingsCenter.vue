<script setup>
import { computed, ref, watch } from "vue";
import CommandSettings from "./commands/CommandSettings.vue";
import DataSetting from "./DataSetting.vue";
import DebugSetting from "./DebugSetting.vue";
import HttpServiceSetting from "./services/HttpServiceSetting.vue";
import LauncherGeneralSettings from "./LauncherGeneralSettings.vue";
import LocalCommandSettings from "./commands/LocalCommandSettings.vue";
import InstalledPluginSetting from "./plugins/InstalledPluginSetting.vue";
import McpServiceSetting from "./services/McpServiceSetting.vue";
import PermissionSetting from "./plugins/PermissionSetting.vue";
import PluginMarketSetting from "./plugins/PluginMarketSetting.vue";
import ProvidersSetting from "./services/ProvidersSetting.vue";
import ScheduledTasksSetting from "./services/ScheduledTasksSetting.vue";
import SearchBox from "../SearchBox.vue";
import ShortcutsSetting from "./commands/ShortcutsSetting.vue";
import SyncSetting from "./SyncSetting.vue";
import ztoolsIcons from "../../assets/ztools-icons.js";
import { settingsGroups, settingsView } from "./views.js";

const props = defineProps({ view: String, settings: Object, hotkey: String });
const emit = defineEmits(["changeView", "notice", "editTools", "editShortcut", "hotkeyUpdated", "reload", "showLicense", "quit", "managePlugin"]);
const { appearanceReady, appearanceSaving, compactHeader } = props.settings.appearance;
const search = ref(null);
const query = ref("");
const installed = ref(null);
const market = ref(null);
const localCommands = ref(null);
const commands = ref(null);
const currentView = computed(() => settingsView(props.view));

watch(() => props.view, () => { query.value = ""; });

function changeView(view) { emit("changeView", view); }
function report(...args) { emit("notice", ...args); }

defineExpose({
  focus: () => search.value?.focus(),
  isModalOpen: () => installed.value?.isModalOpen() || localCommands.value?.isModalOpen(),
  navigateBack: () => market.value?.navigateBack() || installed.value?.navigateBack(),
  showPluginDetails: (name) => installed.value?.showDetails(name),
  reloadCommands: () => commands.value?.load(),
});
</script>

<template>
  <div class="settings-window">
    <div class="search-box-wrapper">
      <SearchBox ref="search" v-model="query" :compact="compactHeader" plugin-title="设置" plugin-cmd="设置"
        :placeholder="currentView?.searchPlaceholder" :show-input="Boolean(currentView?.searchPlaceholder)"
        @clear="changeView('launch')" @settings="changeView('launch')" />
    </div>
    <div class="setting-hone">
      <div class="setting-hone-menu">
        <nav class="settings-sidebar" aria-label="设置中心">
          <div class="menu-list">
            <div v-for="group in settingsGroups" :key="group[0].view" class="settings-menu-group">
              <button v-for="entry in group" :key="entry.view" class="menu-item"
                :aria-current="view === entry.view ? 'page' : undefined" type="button" @click="changeView(entry.view)">
                <span class="menu-icon" aria-hidden="true" v-html="entry.icon"></span>
                <span>{{ entry.label }}</span>
              </button>
            </div>
          </div>
          <div class="settings-back">
            <button class="menu-item" type="button" @click="changeView('launch')">
              <span class="menu-icon" aria-hidden="true" v-html="ztoolsIcons.back"></span>
              <span>返回搜索</span>
            </button>
          </div>
        </nav>
      </div>
      <div class="setting-hone-content">
        <PluginMarketSetting v-if="view === 'market'" ref="market" :query="query"
          @notice="report" @manage="emit('managePlugin', $event)" />
        <InstalledPluginSetting v-else-if="view === 'installed'" ref="installed" :query="query" @notice="report" />
        <LocalCommandSettings v-else-if="view === 'localCommands'" ref="localCommands" :query="query"
          @notice="report" @edit-tools="emit('editTools')" />
        <CommandSettings v-else-if="view === 'commands'" ref="commands" :query="query"
          @notice="report" @shortcut="emit('editShortcut', $event)" />
        <SyncSetting v-else-if="view === 'sync'" :ready="appearanceReady && !appearanceSaving" />
        <ShortcutsSetting v-else-if="view === 'shortcuts'" :query="query" :hotkey="hotkey"
          @notice="report" @edit-shortcut="emit('editShortcut')" @open-commands="changeView('commands')" />
        <ProvidersSetting v-else-if="view === 'providers'" :query="query" @notice="report" />
        <McpServiceSetting v-else-if="view === 'mcp'" :query="query" @notice="report" />
        <DataSetting v-else-if="view === 'data'" @notice="report" />
        <ScheduledTasksSetting v-else-if="view === 'scheduledTasks'" :query="query" @notice="report" />
        <PermissionSetting v-else-if="view === 'permissions'" :query="query" @notice="report" />
        <DebugSetting v-else-if="view === 'debug'" @notice="report" />
        <HttpServiceSetting v-else-if="view === 'httpService'" @notice="report" />
        <LauncherGeneralSettings v-else :settings="settings" :hotkey="hotkey"
          @hotkey-updated="emit('hotkeyUpdated', $event)"
          @reload="emit('reload')" @local-commands="changeView('localCommands')" @show-license="emit('showLicense')"
          @quit="emit('quit')" @notice="report" />
      </div>
    </div>
  </div>
</template>

<style scoped>
.search-box-wrapper { flex-shrink: 0; }
</style>
