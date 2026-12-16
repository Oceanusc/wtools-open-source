import { saveError } from "./saveError.js";
import { ref } from "vue";
import { launcherHost } from "../host/launcher";

export function useStartupSettings(report) {
  const startupEnabled = ref(null);
  const startupBusy = ref(false);
  const startupError = ref("");

  async function loadStartup() {
    if (startupBusy.value) return;
    startupBusy.value = true;
    startupError.value = "";
    try {
      startupEnabled.value = await launcherHost.startupAtLogin(null);
    } catch (error) {
      startupEnabled.value = null;
      startupError.value = String(error);
    } finally {
      startupBusy.value = false;
    }
  }

  async function saveStartup() {
    if (startupBusy.value || startupEnabled.value === null) return;
    const enabled = startupEnabled.value;
    startupBusy.value = true;
    startupError.value = "";
    try {
      startupEnabled.value = await launcherHost.startupAtLogin(enabled);
    } catch (error) {
      startupEnabled.value = !enabled;
      startupError.value = saveError(error);
      report(startupError.value, true);
    } finally {
      startupBusy.value = false;
    }
  }

  return {
    startupEnabled,
    startupBusy,
    startupError,
    loadStartup,
    saveStartup,
  };
}
