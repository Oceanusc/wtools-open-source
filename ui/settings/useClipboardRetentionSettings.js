import { saveError } from "./saveError.js";
import { ref } from "vue";
import { launcherHost } from "../host/launcher";

export function useClipboardRetentionSettings(report) {
  const retentionDays = ref(null);
  const savedRetentionDays = ref(null);
  const retentionSaving = ref(false);
  const retentionError = ref("");

  async function loadRetentionDays() {
    try {
      savedRetentionDays.value = await launcherHost.clipboardRetention(null);
      retentionDays.value = savedRetentionDays.value;
      retentionError.value = "";
    } catch (error) {
      retentionError.value = String(error);
      report(error, true);
    }
  }

  async function saveRetentionDays() {
    if (retentionSaving.value || savedRetentionDays.value === null) return;
    retentionSaving.value = true;
    retentionError.value = "";
    try {
      savedRetentionDays.value = await launcherHost.clipboardRetention(retentionDays.value);
      retentionDays.value = savedRetentionDays.value;
      report("已保存剪贴板历史保留天数");
    } catch (error) {
      retentionDays.value = savedRetentionDays.value;
      retentionError.value = saveError(error);
      report(retentionError.value, true);
    } finally {
      retentionSaving.value = false;
    }
  }

  return {
    retentionDays,
    savedRetentionDays,
    retentionSaving,
    retentionError,
    loadRetentionDays,
    saveRetentionDays,
  };
}
