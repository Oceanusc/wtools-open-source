import { saveError } from "./saveError.js";
import { computed, ref, watch } from "vue";
import { settingsHost } from "../host/settings";
import { syncHost } from "../host/sync";
import { applyAppearance, applyMaterial, applyPrimaryColor, loadAppearance, loadCustomColor, loadMaterial, loadPrimaryColor } from "../shared/theme.js";
import { createSettingsSaveQueue } from "./settingsSaveQueue.js";
import { createAppearanceReader } from "./appearanceImages.js";

const rowChoices = [1, 2, 3, 4];

function readRows(key, fallback) {
  const value = Number(localStorage.getItem(key));
  return rowChoices.includes(value) ? value : fallback;
}

export function useAppearanceSettings(report) {
  const appearance = ref(loadAppearance());
  const material = ref(loadMaterial());
  const primaryColor = ref(loadPrimaryColor());
  const customColor = ref(loadCustomColor());
  const listMode = ref(localStorage.getItem("wtools.searchMode") === "list");
  const compactHeader = ref(localStorage.getItem("wtools.compactHeader") === "true");
  const recentRows = ref(readRows("wtools.recentRows", 2));
  const pinnedRows = ref(readRows("wtools.pinnedRows", 1));
  const syncAppearance = computed(() => ({
    theme: appearance.value, listMode: listMode.value, compactHeader: compactHeader.value,
  }));
  const appearanceReady = ref(false);
  const appearanceSaving = ref(false);
  let savedAppearance;
  // Keep appearance reads and writes in order when cloud updates arrive.
  let appearanceWork = Promise.resolve();

  const windowOpacity = ref(1);
  const lightBgOpacity = ref(1);
  const darkBgOpacity = ref(1);
  const hasWallpaper = ref(false);
  const wallpaperDataUrl = ref(null);
  const hasAvatar = ref(false);
  const avatarDataUrl = ref(null);
  const wallpaperOpacity = ref(0.35);
  const wallpaperBlur = ref(0);
  const appearanceConfigBusy = ref(false);

  function applyAppearanceConfig(snapshot) {
    windowOpacity.value = snapshot.windowOpacity ?? 1;
    lightBgOpacity.value = snapshot.lightBgOpacity ?? 1;
    darkBgOpacity.value = snapshot.darkBgOpacity ?? 1;
    if (snapshot.primaryColor) primaryColor.value = snapshot.primaryColor;
    if (snapshot.customColor) customColor.value = snapshot.customColor;
    hasWallpaper.value = Boolean(snapshot.wallpaperDataUrl);
    wallpaperDataUrl.value = snapshot.wallpaperDataUrl ?? null;
    hasAvatar.value = Boolean(snapshot.avatarDataUrl);
    avatarDataUrl.value = snapshot.avatarDataUrl ?? null;
    wallpaperOpacity.value = snapshot.wallpaperOpacity ?? 0.35;
    wallpaperBlur.value = snapshot.wallpaperBlur ?? 0;
  }

  const readAppearance = createAppearanceReader();
  const reload = () => readAppearance(settingsHost.appearance());
  const appearanceWrites = createSettingsSaveQueue({
    save: (config) => readAppearance(settingsHost.appearance(config)),
    reload,
    apply: applyAppearanceConfig,
    setBusy: (value) => { appearanceConfigBusy.value = value; },
    report,
  });

  function loadAppearanceConfig() {
    return appearanceWrites.run(reload);
  }

  function saveAppearanceConfig(config) {
    return appearanceWrites.save(config);
  }

  function pickWallpaper() {
    if (appearanceConfigBusy.value) return;
    return appearanceWrites.run(() => readAppearance(settingsHost.pickWallpaper()));
  }

  function clearWallpaper() {
    return saveAppearanceConfig({ clearWallpaper: true });
  }

  function pickAvatar() {
    if (appearanceConfigBusy.value) return;
    return appearanceWrites.run(() => readAppearance(settingsHost.pickAvatar()));
  }

  function clearAvatar() {
    return saveAppearanceConfig({ clearAvatar: true });
  }

  function applySyncedAppearance(value) {
    appearance.value = value.theme;
    listMode.value = value.listMode;
    compactHeader.value = value.compactHeader;
  }

  function requestSyncAppearance(change = null) {
    const initial = syncAppearance.value;
    const request = appearanceWork.then(async () => {
      const current = await syncHost.appearance(initial, change);
      savedAppearance = current;
      applySyncedAppearance(current);
      appearanceReady.value = true;
    });
    appearanceWork = request.catch(() => {});
    return request;
  }

  function refreshSyncAppearance() {
    return requestSyncAppearance().catch((error) => report(error, true));
  }

  async function saveSyncAppearance(change) {
    appearanceSaving.value = true;
    try {
      await requestSyncAppearance(change);
    } catch (error) {
      if (savedAppearance) applySyncedAppearance(savedAppearance);
      report(saveError(error), true);
    } finally {
      appearanceSaving.value = false;
    }
  }

  watch(compactHeader, (value) => localStorage.setItem("wtools.compactHeader", String(value)));
  watch(listMode, (value) => localStorage.setItem("wtools.searchMode", value ? "list" : "aggregate"));
  watch(recentRows, (value) => localStorage.setItem("wtools.recentRows", String(value)));
  watch(pinnedRows, (value) => localStorage.setItem("wtools.pinnedRows", String(value)));
  watch(appearance, (choice) => applyAppearance(choice, true));
  watch(material, (choice) => applyMaterial(choice, true));
  watch([primaryColor, customColor], ([choice, hex]) => applyPrimaryColor(choice, true, hex));
  return {
    appearance,
    appearanceReady,
    appearanceSaving,
    compactHeader,
    listMode,
    rowChoices,
    recentRows,
    pinnedRows,
    material,
    primaryColor,
    customColor,
    windowOpacity,
    lightBgOpacity,
    darkBgOpacity,
    hasWallpaper,
    wallpaperDataUrl,
    hasAvatar,
    avatarDataUrl,
    wallpaperOpacity,
    wallpaperBlur,
    appearanceConfigBusy,
    refreshSyncAppearance,
    saveSyncAppearance,
    loadAppearanceConfig,
    saveAppearanceConfig,
    pickWallpaper,
    clearWallpaper,
    pickAvatar,
    clearAvatar,
  };
}
