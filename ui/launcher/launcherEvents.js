export function subscribeLauncherEvents({
  subscribe, view, search, navigation, actions, clipboardHistory, behavior, hide, report,
  activateSearch, refreshSyncAppearance, editShortcut, showInstalledPlugin, changeView,
}) {
  const { model, rows, refresh, resume: resumeSearch } = search;
  const { expanded, clearListSelection, onMainPushResult } = navigation;
  const { togglePin, run } = actions;

  subscribe("tauri://blur", () => {
    return hide(true);
  });
  subscribe("launcher-focus", ({ recaptured, wasHidden }) => {
    resumeSearch();
    behavior.onShown(wasHidden);
    if (recaptured) {
      model.value = { ...model.value, rows: [] };
      clearListSelection();
    }
    expanded.window = false;
    refresh();
    activateSearch();
  });
  subscribe("launcher-window-context", () => {
    if (view.value === "launch") refresh(true);
  });
  subscribe("sync-appearance-changed", refreshSyncAppearance);
  subscribe("launcher-pin", ([revision, index]) => {
    if (revision === model.value.revision) togglePin(index);
  });
  subscribe("launcher-run-as-admin", ([revision, index]) => {
    if (revision === model.value.revision) run(index, true);
  });
  subscribe("launcher-set-shortcut", ([revision, index]) => {
    const row = rows.value[index];
    if (revision === model.value.revision && row) {
      const title = row.kind === "plugin" && row.title !== row.detail ? `${row.title} · ${row.detail}` : row.title;
      editShortcut({
        revision, index, title, shortcut: row.shortcut, clipboardShortcut: row.clipboardShortcut,
        selectionShortcut: row.selectionShortcut, copySelection: row.copySelection,
      });
    }
  });
  subscribe("launcher-plugin-detail", showInstalledPlugin);
  subscribe("launcher-recent-removed", async (error) => {
    if (error) report(error, true);
    else {
      await refresh(true);
      report("已从最近使用中移除");
    }
  });
  subscribe("launcher-menu-error", (error) => report(error, true));
  subscribe("launcher-recommendations-changed", () => {
    if (view.value === "launch") refresh(true);
  });
  subscribe("command-options-changed", () => {
    if (view.value === "launch") refresh();
  });
  subscribe("launcher-main-push", onMainPushResult);
  subscribe("clipboard-history-error", (error) => report(`剪贴板历史：${error}`, true));
  subscribe("clipboard-history-changed", () => {
    if (view.value === "history") return refresh(true);
  });
  subscribe("launcher-clipboard-item", ([revision, index, operation]) => {
    if (revision === model.value.revision) clipboardHistory.value?.applyMenu(index, operation);
  });
  subscribe("panel-pin-result", ([message, error]) => report(message, error));
  subscribe("launcher-open-settings", () => changeView("settings"));
  subscribe("launcher-open-history", () => changeView("history"));
  subscribe("catalog-loaded", () => refresh(true).then(() => {
    if (model.value.note) report(model.value.note, true);
  }));
  subscribe("plugins-changed", () => refresh(true));
}
