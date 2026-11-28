import { ref } from "vue";
import { createSettingsCollectionQueue } from "./settingsCollectionQueue.js";

export function useSettingsCollection({ read, write, report }) {
  const items = ref([]);
  const saving = ref(false);
  const queue = createSettingsCollectionQueue({
    read, write, report,
    apply: (value) => { items.value = value; },
    setBusy: (value) => { saving.value = value; },
  });
  return { items, saving, ...queue };
}
