import { onBeforeUnmount, onMounted, watch } from "vue";
import { launcherHost, listenLauncher } from "../host/launcher";

export function useLauncherWindow({
  view, menuOpen, menu, searchHeaderHeight, updatePrompt, updateBanner, resultsContent, shortcutEditor,
  onKeydown, onPaste, onPointerdown, onFocus, report,
}) {
  let unmounted = false;
  let resizeObserver;
  let lastHeight;
  const unlisten = [];

  function updateWindowHeight() {
    const header = searchHeaderHeight.value + (updateBanner.value?.offsetHeight ?? 0);
    const body = Math.min(600 - header, resultsContent.value?.offsetHeight ?? 0);
    const popup = menu.value;
    // Measure the full menu when it overflows the current window height.
    const menuHeight = popup ? popup.offsetTop + popup.scrollHeight + (popup.offsetHeight - popup.clientHeight) + 12 : 0;
    const shortcutHeight = shortcutEditor.value?.isOpen() ? 284 : 0;
    const height = view.value !== "launch" ? 600 : Math.min(600, Math.max(header + body, menuHeight, shortcutHeight));
    if (height === lastHeight) return;
    lastHeight = height;
    launcherHost.resize(height).catch(() => { if (lastHeight === height) lastHeight = undefined; });
  }

  /**
   * @template {keyof import("../host/launcher").LauncherEvents} EventName
   * @param {EventName} event
   * @param {(payload: import("../host/launcher").LauncherEvents[EventName]) => void} callback
   */
  function subscribe(event, callback) {
    listenLauncher(event, (payload) => {
      if (!unmounted) return callback(payload);
    }).then((dispose) => {
      if (unmounted) dispose();
      else unlisten.push(dispose);
    }).catch((error) => {
      if (!unmounted) report(error, true);
    });
  }

  watch([view, menuOpen, searchHeaderHeight, updatePrompt], updateWindowHeight, { flush: "post" });

  onMounted(() => {
    document.addEventListener("keydown", onKeydown);
    document.addEventListener("paste", onPaste);
    document.addEventListener("pointerdown", onPointerdown);
    window.addEventListener("focus", onFocus);
    resizeObserver = new ResizeObserver(updateWindowHeight);
    resizeObserver.observe(resultsContent.value);
    updateWindowHeight();
  });

  onBeforeUnmount(() => {
    unmounted = true;
    document.removeEventListener("keydown", onKeydown);
    document.removeEventListener("paste", onPaste);
    document.removeEventListener("pointerdown", onPointerdown);
    window.removeEventListener("focus", onFocus);
    resizeObserver?.disconnect();
    unlisten.forEach((dispose) => dispose());
  });

  return { updateWindowHeight, subscribe, isUnmounted: () => unmounted };
}
