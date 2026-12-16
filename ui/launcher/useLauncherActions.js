import { invoke } from "../host/index.js";
import { launcherHost } from "../host/launcher";

export function useLauncherActions({
  search, navigation, isGrid, isSettings, perform, report, resetSearch, switchView, activateSearch, toggleMenu, onHidden,
}) {
  const { rows, model, mainPushGroups, refresh, withCurrentResults, isMainPushRevision } = search;
  const { activeGridEntry, activeIndex } = navigation;

  function run(index, elevated = false) {
    return perform(() => withCurrentResults(async (revision) => {
      if (!rows.value[index]) return;
      const row = rows.value[index];
      const loading = row.kind === "plugin" ? setTimeout(() => report(`正在打开 ${row.title}…`), 350) : undefined;
      try {
        const outcome = await launcherHost.execute({ revision, index, elevated });
        clearTimeout(loading);
        await applyOutcome(outcome);
      } finally {
        clearTimeout(loading);
      }
    }));
  }

  async function applyOutcome(outcome) {
    if (outcome.openClipboardHistory) return switchView("history");
    report(outcome.message);
    if (outcome.history || outcome.hide) {
      resetSearch();
      if (outcome.hide) {
        if (await launcherHost.hide()) onHidden();
        await launcherHost.clearContext();
      }
      await refresh();
    } else if (outcome.refresh) {
      await refresh(true);
    } else if (model.value.note && !outcome.message) {
      report(model.value.note, true);
    }
    if (!outcome.hide) activateSearch();
  }

  function runMainPush(group, item = null) {
    return perform(() => withCurrentResults(async () => {
      if (!isMainPushRevision(group.revision)) return;
      const hide = await launcherHost.executeMainPush({
        revision: group.revision, groupIndex: group.groupIndex, optionIndex: item?.optionIndex ?? null,
      });
      await applyOutcome({ hide });
    }));
  }

  function executeFromInput(event) {
    if (isSettings.value || event.isComposing || event.keyCode === 229) return;
    event.preventDefault();
    if (event.repeat) return;
    const input = event.target;
    return search.onEnter(() => {
      if (document.hasFocus() && document.activeElement === input) executeSelection();
    });
  }

  function executeSelection() {
    const item = isGrid.value ? activeGridEntry.value : null;
    if (item?.groupIndex != null) {
      const group = mainPushGroups.value.find((group) => group.groupIndex === item.groupIndex);
      if (group) runMainPush(group, item);
      return;
    }
    run(activeIndex.value);
  }

  function togglePin(index) {
    return perform(() => withCurrentResults(async (revision) => {
      if (!rows.value[index]?.pinnable) return;
      const pinned = await launcherHost.togglePin({ revision, index });
      await refresh(true);
      report(pinned ? "已固定" : "已取消固定");
      activateSearch();
    }));
  }

  function reload() {
    return perform(async () => {
      toggleMenu(false);
      await invoke("reload");
      report("正在刷新索引");
      await refresh();
      activateSearch();
    });
  }

  function editTools() {
    return perform(async () => {
      toggleMenu(false);
      await invoke("edit_tools");
      report("保存 tools.json 后，使用「刷新索引」加载");
    });
  }

  function showItemMenu(app) {
    if (app.pinnable || app.recommendation) showRowMenu(app.index);
  }

  function showRowMenu(index) {
    withCurrentResults((revision) => {
      launcherHost.showRowMenu({ revision, index }).catch((error) => report(error, true));
    });
  }

  function reorderPins(apps) {
    perform(() => withCurrentResults(async (revision) => {
      await launcherHost.reorderPins({ revision, indices: apps.map((app) => app.index) });
      await refresh(true);
    }));
  }

  return { run, runMainPush, executeFromInput, togglePin, reload, editTools, showItemMenu, showRowMenu, reorderPins };
}
