import { computed, nextTick, reactive, ref, watch } from "vue";
import { LIST_ROW_STRIDE, visibleListRange } from "./launcherList.js";
import { buildAggregateNavigationGrid } from "./navigationGrid";
import { useNavigation } from "../shared/useNavigation";

const hasShellIcon = ({ kind }) => kind === "app" || kind === "system-setting";

export function useLauncherResultNavigation({ results, search, appearance, resultsArea, view, isGrid, isSettings }) {
  const { model, mainPushGroups, loadIcons, receiveMainPush } = search;
  const { recentRows, pinnedRows } = appearance;
  const {
    hasSearchContent, bestSearchResults, bestMatches, recommendations, windowMatchedActions,
    displayApps, pinnedApps, listCommands,
  } = results;
  const selected = ref(-1);
  const scrollTop = ref(0);
  const expanded = reactive({ recent: false, pinned: false, search: false, match: false, recommendations: false, window: false });
  const navigationGrid = computed(() => buildAggregateNavigationGrid({
    hasSearchContent: hasSearchContent.value, bestSearchResults: bestSearchResults.value,
    bestMatches: bestMatches.value, recommendations: recommendations.value, mainPushGroups: mainPushGroups.value,
    windowMatchedActions: windowMatchedActions.value, recommendationsExpanded: expanded.recommendations,
    windowExpanded: expanded.window, displayApps: displayApps.value, pinnedApps: pinnedApps.value,
    showRecentInSearch: true, recentExpanded: expanded.recent, pinnedExpanded: expanded.pinned,
    searchResultsExpanded: expanded.search, bestMatchesExpanded: expanded.match,
    recentRows: recentRows.value, pinnedRows: pinnedRows.value,
  }));
  const { selectedRow, selectedCol, selectedItem: activeGridItem, handleKeydown: navigateGrid, resetSelection } =
    useNavigation(computed(() => "aggregate"), navigationGrid);
  const activeGridEntry = computed(() => activeGridItem.value ?? navigationGrid.value[0]?.items[0]);
  const activeIndex = computed(() => isGrid.value
    ? activeGridEntry.value?.index ?? -1 : listCommands.value[selected.value]?.index ?? -1);
  const activeOption = computed(() => isSettings.value ? undefined
    : isGrid.value ? activeGridEntry.value?.id : listCommands.value[selected.value]?.id);

  const iconTargets = computed(() => {
    if (view.value !== "launch") return [];
    if (isGrid.value) return [...new Set(navigationGrid.value.flatMap(({ items }) => items
      .filter(hasShellIcon).map((item) => item.index)))];
    const { start, end } = visibleListRange(listCommands.value.length, scrollTop.value);
    return listCommands.value.slice(start, end).filter(hasShellIcon).map((item) => item.index);
  });

  watch(recentRows, () => { expanded.recent = false; });
  watch(pinnedRows, () => { expanded.pinned = false; });
  watch([iconTargets, () => model.value.revision], ([indices, revision], [previous, previousRevision]) => {
    if (revision !== previousRevision || indices.length !== previous.length
      || indices.some((index, position) => index !== previous[position])) loadIcons(indices);
  });

  function clearListSelection() {
    selected.value = -1;
  }

  function collapseSearchSections() {
    expanded.search = false;
    expanded.match = false;
    expanded.recommendations = false;
  }

  function select(index, scroll = false) {
    const count = listCommands.value.length;
    selected.value = count ? Math.max(0, Math.min(count - 1, index)) : -1;
    const panel = resultsArea.value;
    if (!scroll || !panel || selected.value < 0) return;
    const start = selected.value * LIST_ROW_STRIDE;
    const end = start + LIST_ROW_STRIDE;
    if (start < panel.scrollTop) panel.scrollTop = start;
    else if (end > panel.scrollTop + panel.clientHeight) panel.scrollTop = end - panel.clientHeight;
    scrollTop.value = panel.scrollTop;
  }

  function currentSelection() {
    const item = isGrid.value ? activeGridEntry.value : listCommands.value[selected.value];
    return item?.selectionKey ? { key: item.selectionKey, kind: item.kind, section: navigationGrid.value[selectedRow.value]?.type } : null;
  }

  function applySearchSelection(keepSelection, previous) {
    const matches = (item) => item.selectionKey === previous.key && item.kind === previous.kind;
    if (previous && isGrid.value) {
      const grid = navigationGrid.value;
      let row = grid.findIndex((row) => row.type === previous.section && row.items.some(matches));
      if (row < 0) row = grid.findIndex((row) => row.items.some(matches));
      if (row >= 0) {
        selectedRow.value = row;
        selectedCol.value = grid[row].items.findIndex(matches);
        nextTick(() => document.getElementById(activeGridItem.value?.id)?.scrollIntoView({ block: "nearest" }));
      } else resetSelection();
    } else if (previous) {
      return select(listCommands.value.findIndex(matches), true);
    }
    if (!keepSelection) {
      resetSelection();
      if (resultsArea.value) resultsArea.value.scrollTop = 0;
      scrollTop.value = 0;
    }
    select(keepSelection ? selected.value : 0, keepSelection);
  }

  function navigateResults(event, run) {
    if (isGrid.value && navigationGrid.value.length
      && (["ArrowUp", "ArrowDown"].includes(event.key)
        || (["ArrowLeft", "ArrowRight"].includes(event.key) && !event.ctrlKey && !event.metaKey && !event.shiftKey))) {
      navigateGrid(event, (item) => run(item.index));
      nextTick(() => document.getElementById(activeGridItem.value?.id)?.scrollIntoView({ block: "nearest" }));
    } else if (!isGrid.value && listCommands.value.length && (event.key === "ArrowDown" || event.key === "ArrowUp")) {
      event.preventDefault();
      select(selected.value + (event.key === "ArrowUp" ? -1 : 1), true);
    }
  }

  /** @param {import("../host/launcher").LauncherEvents["launcher-main-push"]} payload */
  function onMainPushResult([revision, group]) {
    const oldSelection = activeGridItem.value?.id;
    if (!receiveMainPush(revision, group) || !oldSelection) return;
    const row = navigationGrid.value.findIndex(({ items }) => items.some((item) => item.id === oldSelection));
    if (row >= 0) {
      selectedRow.value = row;
      selectedCol.value = navigationGrid.value[row].items.findIndex((item) => item.id === oldSelection);
    }
  }

  return {
    selected, scrollTop, expanded, navigationGrid, selectedRow, selectedCol, activeGridEntry, activeIndex, activeOption,
    clearListSelection, currentSelection, collapseSearchSections, applySearchSelection, navigateResults, onMainPushResult,
  };
}
