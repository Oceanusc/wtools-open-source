import { launcherHost } from "../host/launcher";

export function useLauncherClipboard({ search, perform, report, resetSearch, activateSearch }) {
  const { historyFilter, historyLoading, refresh, withCurrentResults } = search;

  function changeHistoryFilter(filter) {
    historyFilter.value = filter;
    report();
    refresh();
  }

  function clearClipboardHistory() {
    return perform(async () => {
      if (!await launcherHost.clearHistory(historyFilter.value)) return;
      await refresh();
      report("已清空当前类型的剪贴板记录");
      activateSearch();
    });
  }

  function clipboardAction(operation, indices) {
    if (!indices.length || historyLoading.value) return;
    return perform(() => withCurrentResults(async (revision) => {
      await launcherHost.clipboardItem({ revision, indices, operation });
      if (operation === "paste") {
        resetSearch();
        report();
        await refresh();
      } else if (operation === "copy") {
        report("已复制到剪贴板");
      } else if (operation === "remove") {
        report(indices.length === 1 ? "已删除剪贴板记录" : `已删除 ${indices.length} 条剪贴板记录`);
      }
    }));
  }

  function paste() {
    return perform(async () => {
      await launcherHost.paste();
      resetSearch();
      report();
      await refresh();
      activateSearch();
    });
  }

  function dismissContext() {
    return perform(async () => {
      resetSearch();
      await launcherHost.clearContext();
      report();
      await refresh();
      activateSearch();
    });
  }

  return { changeHistoryFilter, clearClipboardHistory, clipboardAction, paste, dismissContext };
}
