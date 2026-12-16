<script setup>
import { computed, nextTick, onBeforeUnmount, onMounted, ref, shallowRef, watch } from "vue";
import AggregateView from "../../components/AggregateView.vue";
import MenuActionIcon from "../../components/MenuActionIcon.vue";
import SearchBox from "../../components/SearchBox.vue";
import ShortcutDialog from "../../components/ShortcutDialog.vue";
import VerticalList from "../../components/VerticalList.vue";
import { isSettingsView } from "../../components/settings/views.js";
import { invoke, isWindowVisible } from "../../host/index.js";
import { launcherHost } from "../../host/launcher";
import { localSearchHost } from "../../host/localSearch";
import { panelHost } from "../../host/panel";
import { useLauncherSettings } from "../../settings/useLauncherSettings.js";
import { useLauncherSearch } from "../../launcher/useLauncherSearch.js";
import { useLauncherResults } from "../../launcher/useLauncherResults.js";
import { useLauncherResultNavigation } from "../../launcher/useLauncherResultNavigation.js";
import { useLauncherWindow } from "../../launcher/useLauncherWindow.js";
import { useLauncherClipboard } from "../../launcher/useLauncherClipboard.js";
import { subscribeLauncherEvents } from "../../launcher/launcherEvents.js";
import { createLauncherBehavior } from "../../launcher/launcherBehavior.js";
import { useLauncherActions } from "../../launcher/useLauncherActions.js";
import { createLauncherKeyboard } from "../../launcher/createLauncherKeyboard.js";
import wtoolsLicense from "../../../LICENSE?raw";
import ztoolsLicense from "../../../licenses/ZTools-MIT.txt?raw";
import ztoolsPluginsLicense from "../../../licenses/ZTools-plugins-MIT.txt?raw";
import everythingLicense from "../../../licenses/Everything-LICENSE.txt?raw";

const launcherSettings = useLauncherSettings(report);
const {
  compactHeader, listMode, recentRows, pinnedRows, refreshSyncAppearance,
  loadAppearanceConfig, windowOpacity, wallpaperDataUrl, wallpaperOpacity, wallpaperBlur,
  avatarDataUrl,
} = launcherSettings.appearance;
const { searchPlaceholder, showRecentInSearch, showMatchRecommendation, autoClear, general, loadGeneralSettings } = launcherSettings.general;
const { loadRetentionDays } = launcherSettings.clipboard;
const {
  updatePrompt, checkingUpdate, checkUpdate, installingUpdate, updateStatus, installUpdate, dismissUpdate, openUpdatePage,
} = launcherSettings.updates;

const view = ref("launch");
const query = ref("");
const search = ref(null);
const clipboardHistory = ref(null);
const settingsCenter = ref(null);
const historyComponent = shallowRef(null);
const settingsComponent = shallowRef(null);
const resultsArea = ref(null);
const menu = ref(null);
const resultsContent = ref(null);
const updateBanner = ref(null);
const licenseDialog = ref(null);
const shortcutEditor = ref(null);
const notice = ref("");
const noticeError = ref(false);
const menuOpen = ref(false);
const searchHeaderHeight = computed(() => compactHeader.value ? 44 : 58);
const isGrid = computed(() => view.value === "launch" && !listMode.value);
const isSettings = computed(() => isSettingsView(view.value));
const launcherSearch = useLauncherSearch({
  view, query, isSettings, isGrid, report,
  getSelection: () => navigation.currentSelection(),
  onResults: (keep, selection) => applySearchSelection(keep, selection),
});
const {
  model, historyFilter, historyLoading, rows, context, icons, mainPushGroups, refresh,
} = launcherSearch;
const results = useLauncherResults({ rows, icons, view, query, context });
const {
  hasSearchContent, windowMatchedActions, recommendations, listCommands, recentApps,
  displayApps, pinnedApps, bestSearchResults, bestMatches,
} = results;
const navigation = useLauncherResultNavigation({
  results, search: launcherSearch, appearance: launcherSettings.appearance, resultsArea, view, isGrid, isSettings,
});
const {
  selected, scrollTop, expanded, navigationGrid, selectedRow, selectedCol, activeOption,
  collapseSearchSections, applySearchSelection,
} = navigation;
let busy = false;
let clearTimer;
const actions = useLauncherActions({
  search: launcherSearch, navigation, isGrid, isSettings, perform, report, resetSearch, switchView, activateSearch, toggleMenu, onHidden: () => behavior.onHidden(),
});
const { run, runMainPush, executeFromInput, reload, editTools, showItemMenu, showRowMenu, reorderPins } = actions;
const clipboard = useLauncherClipboard({
  search: launcherSearch, perform, report, resetSearch, activateSearch,
});
const { changeHistoryFilter, clearClipboardHistory, clipboardAction, paste, dismissContext } = clipboard;
const onKeydown = createLauncherKeyboard({
  view, query, context, general, isSettings, menuOpen, licenseDialog, shortcutEditor, settingsCenter,
  actions, clipboard, navigation, toggleMenu, activateSearch, hide, changeView,
});
const { updateWindowHeight, subscribe, isUnmounted } = useLauncherWindow({
  view, menuOpen, menu, searchHeaderHeight, updatePrompt, updateBanner, resultsContent, shortcutEditor,
  onKeydown, onPaste, onPointerdown, onFocus: onWindowFocus, report,
});


function report(value = "", isError = false) {
  clearTimeout(clearTimer);
  notice.value = value == null ? "" : String(value);
  noticeError.value = isError;
  if (value && !isError) clearTimer = setTimeout(() => report(), 2600);
}

function activateSearch() {
  return nextTick(() => {
    if (view.value === "history") clipboardHistory.value?.focus();
    else (isSettings.value ? settingsCenter.value : search.value)?.focus();
  });
}

function toggleMenu(open) {
  menuOpen.value = open;
  if (open) nextTick(() => menu.value?.querySelector("button")?.focus({ preventScroll: true }));
}

async function perform(action) {
  if (busy) return;
  busy = true;
  try { await action(); }
  catch (error) { report(error, true); activateSearch(); }
  finally { busy = false; }
}

function resetSearch() {
  query.value = "";
  view.value = "launch";
}

function changeView(value) {
  return perform(() => switchView(value));
}

async function showInstalledPlugin(name) {
  await changeView("installed");
  await nextTick();
  if (view.value === "installed") settingsCenter.value?.showPluginDetails(name);
}

async function switchView(value) {
  toggleMenu(false);
  if (view.value === value) return activateSearch();
  launcherSearch.cancelEnter();
  // Load before switching so focus and plugin detail handlers can use the mounted view.
  if (value === "history" && !historyComponent.value) {
    historyComponent.value = (await import("../../components/ClipboardHistory.vue")).default;
  } else if (isSettingsView(value) && !settingsComponent.value) {
    settingsComponent.value = (await import("../../components/settings/LauncherSettingsCenter.vue")).default;
  }
  await launcherHost.clearContext();
  if (isUnmounted()) return;
  if (!isSettings.value || !isSettingsView(value)) {
    model.value = { ...model.value, rows: [], input: null, historyCount: 0 };
  }
  view.value = value;
  if (value === "history") historyFilter.value = "all";
  query.value = "";
  report();
  await refresh();
  return activateSearch();
}

function openSuperPanel() {
  toggleMenu(false);
  panelHost.open().catch((error) => report(error, true));
}

function openLocalSearch() {
  toggleMenu(false);
  localSearchHost.open().catch((error) => report(error, true));
}

async function hide(onlyIfUnfocused = false) {
  launcherSearch.cancelEnter();
  toggleMenu(false);
  try {
    if (await launcherHost.hide(onlyIfUnfocused)) behavior.onHidden();
  } catch (error) { report(error, true); }
}

function quitLauncher() {
  toggleMenu(false);
  return invoke("quit_launcher").catch((error) => report(error, true));
}

function showLicense() {
  toggleMenu(false);
  licenseDialog.value?.showModal();
}

function editShortcut(target = null) {
  shortcutEditor.value?.open(target);
  updateWindowHeight();
}

async function refreshAfterShortcut(target) {
  if (target?.commandId) await settingsCenter.value?.reloadCommands();
  else if (target) await refresh(true);
}

function closeShortcutDialog() {
  updateWindowHeight();
  activateSearch();
}

function onPaste(event) {
  if (view.value === "launch" && !menuOpen.value && !licenseDialog.value?.open && !shortcutEditor.value?.isOpen()) {
    event.preventDefault();
    paste();
  }
}

function onPointerdown(event) {
  if (menuOpen.value && !menu.value?.contains(event.target)) toggleMenu(false);
}

const behavior = createLauncherBehavior({
  getSettings: () => ({ ...general.value, autoClear: autoClear.value }),
  getView: () => view.value,
  clearQuery: () => { query.value = ""; },
  returnToSearch: () => {
    licenseDialog.value?.close();
    shortcutEditor.value?.dismiss();
    resetSearch();
    report();
  },
  releaseCaches: async (isStillHidden) => {
    try {
      if (await launcherHost.sleep() && isStillHidden()) launcherSearch.releaseCaches();
    } catch (error) { report(error, true); }
  },
});

function onWindowFocus() {
  behavior.cancelTimers();
  if (document.activeElement === document.body) activateSearch();
  refreshSyncAppearance();
  checkUpdate();
}

function dismissUpdatePrompt() {
  dismissUpdate();
  activateSearch();
}

watch(query, () => {
  if (isSettings.value) return;
  collapseSearchSections();
  report();
  refresh();
});

onMounted(() => {
  subscribe("app-update-progress", (message) => {
    if (installingUpdate.value) updateStatus.value = message;
  });
  subscribeLauncherEvents({
    subscribe, view, search: launcherSearch, navigation, actions, clipboardHistory, behavior, hide, report,
    activateSearch, refreshSyncAppearance, editShortcut, showInstalledPlugin, changeView,
  });
  refreshSyncAppearance();
  loadRetentionDays();
  loadAppearanceConfig();
  loadGeneralSettings().then(() => {
    if (!isUnmounted()) return behavior.onStartup(isWindowVisible);
  }).catch((error) => report(error, true));
  checkUpdate();
  refresh().then(() => {
    if (isUnmounted()) return;
    if (model.value.note) report(model.value.note, true);
    return activateSearch();
  });
});

onBeforeUnmount(() => {
  clearTimeout(clearTimer);
  behavior.dispose();
});
</script>


<template>
  <main class="app-container" :style="{ opacity: view === 'launch' ? windowOpacity : 1 }">
    <div v-show="view === 'launch'" class="search-window">
      <div
        v-if="wallpaperDataUrl"
        class="search-wallpaper-layer"
        aria-hidden="true"
        :style="{
          backgroundImage: `url(${wallpaperDataUrl})`,
          opacity: wallpaperOpacity,
          filter: wallpaperBlur > 0 ? `blur(${wallpaperBlur}px)` : undefined,
        }"
      ></div>
      <div class="search-box-wrapper">
        <SearchBox ref="search" v-model="query" :placeholder="searchPlaceholder || '搜索应用或输入命令'" :context="context"
          :avatar-url="avatarDataUrl" :compact="compactHeader" :has-results="isGrid ? navigationGrid.length > 0 : listCommands.length > 0" :active-option="activeOption"
          @composing="launcherSearch.cancelEnter" @clear="dismissContext" @execute="executeFromInput" @settings="changeView('settings')" @menu="toggleMenu(!menuOpen)" />
      </div>

      <div v-if="updatePrompt" ref="updateBanner" class="app-update">
        <span role="status">{{ installingUpdate ? updateStatus : `发现 WTools 新版本 v${updatePrompt}` }}</span>
        <button type="button" class="control-btn primary" :disabled="checkingUpdate || installingUpdate" @click="installUpdate">
          立即更新
        </button>
        <button type="button" class="control-btn" :disabled="installingUpdate" @click="openUpdatePage">查看下载</button>
        <button type="button" class="control-btn" :disabled="installingUpdate" @click="dismissUpdatePrompt">稍后</button>
      </div>

      <div ref="resultsArea" class="scrollable-content" :style="{ maxHeight: (compactHeader ? 556 : 542) + 'px' }"
        @scroll="scrollTop = $event.currentTarget.scrollTop">
        <div id="results" ref="resultsContent" role="listbox" aria-label="搜索结果">
          <AggregateView v-if="isGrid" v-model:recent-expanded="expanded.recent" v-model:pinned-expanded="expanded.pinned"
            v-model:search-results-expanded="expanded.search" v-model:best-matches-expanded="expanded.match"
            v-model:recommendations-expanded="expanded.recommendations" v-model:window-expanded="expanded.window"
            :search-query="query" :pasted-image="context?.preview" :pasted-files="context?.files"
            :pasted-text="context?.kind === 'text' || (context?.kind === 'image' && !context.preview) ? context.label : null" :display-apps="displayApps" :pinned-apps="pinnedApps"
            :best-search-results="bestSearchResults" :best-matches="bestMatches" :recommendations="showMatchRecommendation ? recommendations : []"
            :main-push-groups="mainPushGroups" :window-matched-actions="windowMatchedActions" window-match-title="窗口命令"
            :loading="model.loading" :navigation-grid="navigationGrid" :selected-row="selectedRow" :selected-col="selectedCol"
            :show-recent-in-search="showRecentInSearch" :recent-rows="recentRows" :pinned-rows="pinnedRows"
            :recent-title="recentApps.length ? '最近使用' : '应用'"
            @select="run($event.index)" @select-recommendation="run($event.index)" @select-window="run($event.index)"
            @select-main-push="runMainPush" @enter-main-push-app="runMainPush"
            @contextmenu="showItemMenu" @update:pinned-order="reorderPins" />
          <VerticalList v-else-if="hasSearchContent || windowMatchedActions.length"
            :apps="listCommands" :selected-index="selected"
            :search-query="query" :scroll-top="scrollTop" @select="run($event.index)" @contextmenu="showItemMenu" />
        </div>
      </div>
    </div>

    <component :is="historyComponent" v-if="view === 'history'" ref="clipboardHistory" v-model="query" :rows="rows" :revision="model.revision"
      :filter="historyFilter" :history-count="model.historyCount" :loading="historyLoading"
      @filter="changeHistoryFilter" @close="changeView('launch')" @clear="clearClipboardHistory"
      @action="clipboardAction" @menu="showRowMenu" />

    <component :is="settingsComponent" v-if="isSettings" ref="settingsCenter"
      :view="view" :settings="launcherSettings" :hotkey="model.hotkey" @change-view="changeView" @notice="report"
      @edit-tools="editTools" @edit-shortcut="editShortcut" @hotkey-updated="model.hotkey = $event" @reload="reload" @show-license="showLicense"
      @quit="quitLauncher" @manage-plugin="showInstalledPlugin" />

    <div v-if="notice" class="notice" :class="{ error: noticeError }" role="status">{{ notice }}</div>
    <div v-if="menuOpen" ref="menu" class="menu" :style="{ '--menu-top': `${searchHeaderHeight}px` }">
      <button type="button" @click="changeView('settings')"><MenuActionIcon name="settings" />设置中心</button>
      <button type="button" @click="changeView('history')"><MenuActionIcon name="clipboard" />剪贴板</button>
      <button type="button" @click="openLocalSearch"><MenuActionIcon name="search" />本地搜索</button>
      <button type="button" @click="openSuperPanel"><MenuActionIcon name="panel" />超级面板</button>
      <button type="button" @click="hide()"><MenuActionIcon name="minimize" />收起</button>
      <button type="button" @click="quitLauncher"><MenuActionIcon name="quit" />退出 WTools</button>
    </div>
    <dialog ref="licenseDialog" aria-label="开源许可证" @close="activateSearch">
      <h2>开源许可证</h2>
      <h3>WTools · MIT</h3>
      <pre class="license-text">{{ wtoolsLicense }}</pre>
      <h3>ZTools 界面与资源 · MIT</h3>
      <pre class="license-text">{{ ztoolsLicense }}</pre>
      <h3>ZTools 插件代码 · MIT</h3>
      <pre class="license-text">{{ ztoolsPluginsLicense }}</pre>
      <h3>Everything · 许可证</h3>
      <pre class="license-text">{{ everythingLicense }}</pre>
      <form method="dialog" class="dialog-actions"><button class="control-btn" type="submit">关闭</button></form>
    </dialog>
    <ShortcutDialog ref="shortcutEditor" v-model:hotkey="model.hotkey" :refresh-results="refreshAfterShortcut"
      @close="closeShortcutDialog" @notice="report" />
  </main>
</template>

<!-- Layout styles from ZTools (MIT), a4d0459: App.vue and SearchResults.vue. -->
<style scoped>
.app-container {
  width: 100%;
  display: flex;
  flex-direction: column;
  outline: none;
  overflow: hidden; /* 隐藏所有滚动条 */
  border-radius: 8px; /* Windows 11 圆角 */
}
.search-window {
  width: 100%;
  height: 100%;
  display: flex;
  flex-direction: column;
  position: relative;
  z-index: 1;
  /* overflow: hidden; 隐藏所有滚动条 */
  /* border-radius: 8px; Windows 11 圆角 */
}


.search-box-wrapper {
  flex-shrink: 0;
}

.app-update {
  display: flex;
  align-items: center;
  flex-shrink: 0;
  gap: 8px;
  padding: 6px 12px;
  background: var(--bg-secondary);
  border-bottom: 1px solid var(--border-color);
}
.app-update span {
  flex: 1;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}

.app-container { height: 100%; }
.search-wallpaper-layer {
  position: absolute;
  inset: -16px;
  z-index: 0;
  background-size: cover;
  background-position: center;
  background-repeat: no-repeat;
  pointer-events: none;
}
.search-window > :not(.search-wallpaper-layer) {
  position: relative;
  z-index: 1;
}
.scrollable-content {
  overflow-y: auto;
  overflow-x: hidden;
  user-select: none;
}
</style>
