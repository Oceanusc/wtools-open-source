import { ref, watch } from "vue";
import { settingsHost } from "../host/settings";
import { createSettingsSaveQueue } from "./settingsSaveQueue.js";

export function useGeneralSettings(report) {
  const searchPlaceholder = ref(localStorage.getItem("wtools.searchPlaceholder") || "搜索应用或输入命令");
  const showRecentInSearch = ref(localStorage.getItem("wtools.showRecentInSearch") !== "false");
  const showMatchRecommendation = ref(localStorage.getItem("wtools.showMatchRecommendation") !== "false");
  const autoClear = ref(localStorage.getItem("wtools.autoClear") || "never");
  const general = ref({
    terminalType: "default",
    terminalCustomCommand: "",
    searchPlaceholder: "搜索应用或输入命令",
    showRecentInSearch: true,
    showMatchRecommendation: true,
    localAppSearch: true,
    spaceOpenCommand: false,
    tabKeyFunction: "navigate",
    tabTargetCommand: "",
    autoPaste: "off",
    mainWindowSleep: false,
    mainWindowSleepSeconds: 60,
    autoClear: "never",
    hideMainWindowOnPluginEsc: false,
    autoBackToSearch: "never",
    pluginDefaultHeight: 600,
    proxyEnabled: false,
    proxyUrl: "",
    devtoolsMode: "detach",
    disableGpu: false,
  });
  const generalSaving = ref(false);
  function applyGeneralSettings(next) {
    general.value = next;
    searchPlaceholder.value = next.searchPlaceholder;
    showRecentInSearch.value = next.showRecentInSearch;
    showMatchRecommendation.value = next.showMatchRecommendation;
    autoClear.value = next.autoClear;
  }

  let savedGeneralSettings;

  async function readGeneralSettings() {
    savedGeneralSettings = await settingsHost.general();
    return savedGeneralSettings;
  }

  const generalWrites = createSettingsSaveQueue({
    save: async (patch) => {
      const current = savedGeneralSettings ?? await readGeneralSettings();
      savedGeneralSettings = await settingsHost.general({ ...current, ...patch });
      return savedGeneralSettings;
    },
    reload: readGeneralSettings,
    apply: applyGeneralSettings,
    setBusy: (value) => { generalSaving.value = value; },
    report,
  });
  function loadGeneralSettings() {
    return generalWrites.run(readGeneralSettings);
  }

  function saveGeneralSettings(patch) {
    return generalWrites.save(patch ?? {
      ...general.value,
      searchPlaceholder: searchPlaceholder.value,
      showRecentInSearch: showRecentInSearch.value,
      showMatchRecommendation: showMatchRecommendation.value,
      autoClear: autoClear.value,
    });
  }

  watch(searchPlaceholder, (value) => localStorage.setItem("wtools.searchPlaceholder", value));
  watch(showRecentInSearch, (value) => localStorage.setItem("wtools.showRecentInSearch", String(value)));
  watch(showMatchRecommendation, (value) => localStorage.setItem("wtools.showMatchRecommendation", String(value)));
  watch(autoClear, (value) => localStorage.setItem("wtools.autoClear", value));

  return {
    searchPlaceholder,
    showRecentInSearch,
    showMatchRecommendation,
    autoClear,
    general,
    generalSaving,
    loadGeneralSettings,
    saveGeneralSettings,
  };
}
