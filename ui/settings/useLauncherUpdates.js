// @ts-check
import { computed, ref } from "vue";
import { launcherHost } from "../host/launcher";

const CHECK_INTERVAL = 24 * 60 * 60 * 1000;
const RETRY_DELAY = 60 * 60 * 1000;

/** @param {(message: unknown, error?: boolean) => void} report */
export function useLauncherUpdates(report) {
  const updateVersion = ref(/** @type {string | null} */ (null));
  const checkingUpdate = ref(false);
  const installingUpdate = ref(false);
  const updateStatus = ref("");
  const dismissedVersion = ref(/** @type {string | null} */ (null));
  const updatePrompt = computed(() =>
    updateVersion.value === dismissedVersion.value ? null : updateVersion.value);
  let nextCheck = 0;

  async function checkUpdate(manual = false) {
    if (checkingUpdate.value || installingUpdate.value || (!manual && Date.now() < nextCheck)) return;
    checkingUpdate.value = true;
    try {
      updateVersion.value = await launcherHost.checkAppUpdate();
      nextCheck = Date.now() + CHECK_INTERVAL;
      if (manual) {
        dismissedVersion.value = null;
        if (!updateVersion.value) report("已是最新版本");
      }
    } catch (error) {
      nextCheck = Date.now() + RETRY_DELAY;
      if (manual) report(error, true);
    } finally {
      checkingUpdate.value = false;
    }
  }

  async function installUpdate() {
    if (!updateVersion.value || checkingUpdate.value || installingUpdate.value) return;
    installingUpdate.value = true;
    updateStatus.value = "正在确认更新版本…";
    try {
      await launcherHost.installAppUpdate(updateVersion.value);
    } catch (error) {
      installingUpdate.value = false;
      updateStatus.value = "";
      report(error, true);
    }
  }

  function dismissUpdate() {
    dismissedVersion.value = updateVersion.value;
  }

  function openUpdatePage() {
    return launcherHost.openAppUpdatePage().catch((error) => report(error, true));
  }

  return {
    updateVersion, checkingUpdate, installingUpdate, updatePrompt, updateStatus,
    checkUpdate, installUpdate, dismissUpdate, openUpdatePage,
  };
}
