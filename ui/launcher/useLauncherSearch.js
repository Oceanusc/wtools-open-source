import { computed, onBeforeUnmount, ref, shallowRef } from "vue";
import { launcherHost } from "../host/launcher.ts";
import { releaseIconCache } from "../shared/appearance-adapter.js";

const MAIN_PUSH_DELAY = 200;
// The host accepts up to 24 indices per icon request.
const ROW_ICON_BATCH_SIZE = 24;

/** @typedef {import("../host/launcher").SearchResponse} SearchResponse */
/** @typedef {Omit<SearchResponse, "revision" | "loading" | "note"> & Partial<Pick<SearchResponse, "revision" | "loading" | "note">>} SearchModel */

export function useLauncherSearch({
  view, query, isSettings, isGrid, getSelection, onResults, report,
}) {
  const historyFilter = ref(/** @type {import("../host/launcher").HistoryFilter} */ ("all"));
  const historyLoading = ref(false);
  /** @type {import("vue").Ref<SearchModel>} */
  // Host responses are replaced as a whole, including their read-only rows.
  const model = shallowRef({
    rows: [],
    input: null,
    total: 0,
    historyCount: 0,
    hotkey: "",
  });
  const rows = computed(() => model.value.rows);
  const context = computed(() => view.value === "launch" ? model.value.input : null);
  /** @type {import("vue").Ref<Record<number, import("../shared/ztools-types").IconSource[] | null>>} */
  const icons = ref({});
  const mainPushGroups = ref([]);
  let requestId = 0;
  const page = String(performance.timeOrigin);
  let appliedRequestId = 0;
  let pending = Promise.resolve();
  let queuedEnter = null;
  let iconLoad = { indices: [], running: false };
  let mainPushTimer;
  let mainPushRevision;
  let suspended = false;

  function requestMainPush(revision, enabled) {
    launcherHost.searchMainPush(revision, enabled).catch(() => {});
  }

  function refresh(preserveSelection = false) {
    if (suspended) return pending;
    cancelEnter();
    const request = ++requestId;
    clearTimeout(mainPushTimer);
    mainPushRevision = null;
    mainPushGroups.value = [];
    const history = view.value === "history";
    historyLoading.value = history;
    if (isSettings.value) {
      if (model.value.revision != null) requestMainPush(model.value.revision, false);
      return pending;
    }
    const args = {
      page, requestId: request,
      query: query.value,
      history,
      historyFilter: history ? historyFilter.value : null,
    };
    pending = Promise.resolve().then(async () => {
      if (request !== requestId) return;
      try {
        const next = await launcherHost.search(args);
        if (request !== requestId) return;
        iconLoad = { indices: [], running: false };
        icons.value = {};
        const selection = preserveSelection ? getSelection() : null;
        model.value = next;
        appliedRequestId = request;
        onResults(preserveSelection, selection);
        const input = context.value;
        const canPush = isGrid.value && (input ? input.kind === "text" : !!query.value.trim());
        if (canPush) mainPushRevision = next.revision;
        mainPushTimer = setTimeout(() => {
          if (request !== requestId) return;
          requestMainPush(next.revision, canPush);
        }, canPush ? MAIN_PUSH_DELAY : 0);
      } catch (error) {
        if (request === requestId) {
          iconLoad = { indices: [], running: false };
          icons.value = {};
          model.value = { ...model.value, rows: [], revision: undefined };
          onResults(false, null);
          report(error, true);
        }
      } finally {
        if (request === requestId) historyLoading.value = false;
      }
    });
    return pending;
  }

  // Run the action only while the search that supplied its row is still current.
  function withCurrentResults(action) {
    const { revision } = model.value;
    if (appliedRequestId === requestId && revision != null) return action(revision);
  }

  function cancelEnter() {
    queuedEnter = null;
  }

  // Resolve the selection after onResults, never reuse an index from the previous query.
  function onEnter(action) {
    if (suspended || view.value !== "launch" || queuedEnter) return;
    if (appliedRequestId === requestId) return withCurrentResults(action);
    const request = requestId;
    const input = query.value;
    queuedEnter = action;
    return pending.then(() => {
      if (request !== requestId || queuedEnter !== action) return;
      cancelEnter();
      if (view.value === "launch" && query.value === input) return withCurrentResults(action);
    });
  }

  function isMainPushRevision(revision) {
    return mainPushRevision === revision;
  }

  function releaseCaches() {
    cancelEnter();
    releaseIconCache();
    suspended = true;
    historyLoading.value = false;
    requestId++;
    clearTimeout(mainPushTimer);
    mainPushRevision = null;
    mainPushGroups.value = [];
    iconLoad = { indices: [], running: false };
    icons.value = {};
    model.value = { ...model.value, rows: [], revision: undefined };
  }

  /**
   * @param {number} revision
   * @param {import("../host/launcher").LauncherPushGroup} group
   */
  function receiveMainPush(revision, group) {
    if (!isMainPushRevision(revision) || model.value.revision !== revision || !isGrid.value) return false;
    const { groupIndex } = group;
    const items = group.items.map((item, optionIndex) => ({
      ...item,
      id: `main-push-${groupIndex}-${optionIndex}`,
      groupIndex,
      optionIndex,
    }));
    mainPushGroups.value = [
      ...mainPushGroups.value.filter((item) => item.groupIndex !== groupIndex),
      { ...group, revision, items },
    ].sort((a, b) => a.groupIndex - b.groupIndex);
    return true;
  }

  async function loadIcons(indices) {
    const load = iconLoad;
    const revision = model.value.revision;
    if (!load || revision == null) return;
    const isCurrent = () => load === iconLoad && requestId === appliedRequestId;
    load.indices = indices;
    if (load.running) return;

    // Finish the in-flight batch, then use the latest visible indices.
    load.running = true;
    let retried = false;
    try {
      while (isCurrent()) {
        const batch = load.indices.filter((index) => !Object.hasOwn(icons.value, index))
          .slice(0, ROW_ICON_BATCH_SIZE);
        if (!batch.length) return;
        let result;
        try {
          result = new Map(await launcherHost.rowIcons({ revision, indices: batch }));
          retried = false;
        } catch {
          if (retried || !isCurrent()) return;
          retried = true;
          await new Promise(resolve => setTimeout(resolve, 150));
          continue;
        }
        if (!isCurrent()) return;
        for (const index of batch) icons.value[index] = result.get(index) ?? null;
      }
    } finally {
      load.running = false;
    }
  }

  onBeforeUnmount(() => {
    cancelEnter();
    requestId++;
    iconLoad = null;
    clearTimeout(mainPushTimer);
  });

  return {
    model,
    historyFilter,
    historyLoading,
    rows,
    context,
    icons,
    mainPushGroups,
    refresh,
    withCurrentResults,
    onEnter,
    cancelEnter,
    isMainPushRevision,
    receiveMainPush,
    loadIcons,
    releaseCaches,
    resume: () => { suspended = false; },
  };
}
