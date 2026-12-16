import { useAppearanceSettings } from "./useAppearanceSettings.js";
import { useGeneralSettings } from "./useGeneralSettings.js";
import { useStartupSettings } from "./useStartupSettings.js";
import { useClipboardRetentionSettings } from "./useClipboardRetentionSettings.js";
import { useLauncherUpdates } from "./useLauncherUpdates.js";

export function useLauncherSettings(report) {
  return {
    updates: useLauncherUpdates(report),
    appearance: useAppearanceSettings(report),
    general: useGeneralSettings(report),
    startup: useStartupSettings(report),
    clipboard: useClipboardRetentionSettings(report),
  };
}
